// SPDX-License-Identifier: GPL-3.0-or-later
//! The switches of the outputs' groups as they slide (Wayfire's vswitch; m4-plan E8).
//!
//! The groups of an output lie on a wall, each at its cell of the grid, a cell the output's
//! size and the gap apart; the output views the wall at the group it shows. A switch moves the
//! view from the group shown before to the one shown now: the windows the switch hid slide
//! out ahead of those it showed, the gap between them (the windows of neither group stay
//! where they are: one taken along, one of no group). A switch during a slide goes on from
//! where the view is, its windows' places on the wall told from the group shown now; a
//! window it takes along leaves the wall and is drawn where it is from then on, as does a
//! window that leaves the output. A switch during a slide that does not slide (at once, a
//! fade) ends it.
//!
//! Each window's place is kept in logical pixels from the group shown last, so a window is
//! drawn moved by its place less the view's. The window manager hides the windows the
//! switch hid at once; fx draws them on until the view arrives.
//!
//! Time: each output keeps the changes of its slide (a switch, the end of a slide, a window
//! that left), each from the simulation's time it took effect at, as a window's transition
//! keeps its steps: a frame whose target is before a change sees the slide before it
//! (ADR-006 decision 8).

use std::collections::{BTreeMap, VecDeque};

use koke_anim::{Anim, VectorSpace};
use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_time::MonoTime;
use koke_timing::MAX_SIM_ADVANCE;

use super::declared::Kind;
use super::{EffectParams, Fx, Motion, Place, TransitionSpec};
use crate::input::OutputId;
use crate::wm::WindowId;

/// Wayfire's gap between the groups, in logical pixels, when the transition does not say.
const GAP: u32 = 20;

/// A switch of an output's group, as fx slides it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GroupSwitch {
    pub(crate) output: OutputId,
    /// How many cells across and down the group shown now lies from the one shown before.
    pub(crate) cells: (i64, i64),
    /// The output's logical size: a cell less the gap.
    pub(crate) size: Size<f64, GlobalLogical>,
    /// The windows on the output the switch hid.
    pub(crate) hidden: Vec<WindowId>,
    /// The windows on the output the switch showed.
    pub(crate) shown: Vec<WindowId>,
    /// The windows on the output shown before and after the switch (taken along, of no
    /// group): drawn where they are, though a slide under way drew them on the wall.
    pub(crate) stays: Vec<WindowId>,
}

type Offset = Point<f64, GlobalLogical>;

/// The outputs' slides, by output.
#[derive(Debug, Default)]
pub(super) struct Slides(BTreeMap<OutputId, Timeline>);

/// One output's slide as it changed: the changes, oldest first. A frame for a target sees
/// the latest change that took effect at or before it (the first, before them all).
#[derive(Debug)]
struct Timeline {
    /// Never empty; their times do not decrease.
    steps: VecDeque<Step>,
}

/// One change of an output's slide.
#[derive(Debug)]
struct Step {
    /// The simulation's time the change took effect at.
    effective_at: MonoTime,
    /// The slide from then on; `None`: none (a switch that does not slide ended it).
    slide: Option<Slide>,
}

/// An output's slide.
#[derive(Clone, Debug)]
struct Slide {
    /// Where each window it draws has its group on the wall, from the group shown last.
    walls: BTreeMap<WindowId, Offset>,
    /// Where the view of the wall is, from the group shown last: it goes to zero.
    view: Anim<Offset>,
    /// When it ends; `None` past the end of time.
    end: Option<MonoTime>,
}

impl Timeline {
    /// The slide a frame for `target` sees.
    fn at(&self, target: MonoTime) -> Option<&Slide> {
        let seen = self
            .steps
            .partition_point(|step| step.effective_at <= target)
            .max(1);
        self.steps[seen - 1].slide.as_ref()
    }

    /// Whether a frame for `target` sees the slide as it was before its latest change.
    fn changes_after(&self, target: MonoTime) -> bool {
        self.steps.len() > 1
            && (self.steps.back()).is_some_and(|latest| latest.effective_at > target)
    }

    /// The slide from the latest change on.
    fn latest(&self) -> Option<&Slide> {
        self.steps.back().and_then(|step| step.slide.as_ref())
    }

    /// Adds `step`, which took effect at or after every step: one that took effect at the
    /// same time no frame can see any more.
    fn push(&mut self, step: Step) {
        if self
            .steps
            .back()
            .is_some_and(|last| last.effective_at == step.effective_at)
        {
            self.steps.pop_back();
        }
        self.steps.push_back(step);
    }

    /// Drops the changes no frame can see any more with the simulation at `sim_now`: those
    /// over (replaced, or at their ends) `MAX_SIM_ADVANCE` before it. Whether any is left.
    fn keep_visible(&mut self, sim_now: MonoTime) -> bool {
        while let Some(first) = self.steps.front() {
            let over = match (self.steps.get(1), &first.slide) {
                (Some(next), _) => Some(next.effective_at),
                (None, Some(slide)) => slide.end,
                (None, None) => Some(first.effective_at),
            };
            let seen = over
                .and_then(|over| over.checked_add(MAX_SIM_ADVANCE))
                .is_none_or(|kept| sim_now < kept);
            if seen {
                break;
            }
            self.steps.pop_front();
        }
        !self.steps.is_empty()
    }
}

/// How far apart the groups `cells` across and down lie on an output of `size`'s wall, the
/// gap of `spec`'s [`EffectParams::Slide`] (Wayfire's 20 pixels without one) between them,
/// logical px: a declared group switch's step (`SWITCH_DX`, `SWITCH_DY`; m7-plan 4.4's slide,
/// the wall staying in Rust).
pub(crate) fn slide_step(
    cells: (i64, i64),
    size: Size<f64, GlobalLogical>,
    spec: Option<&TransitionSpec>,
) -> [f64; 2] {
    let gap = gap_of(spec);
    [
        (size.w() + gap) * cells.0 as f64,
        (size.h() + gap) * cells.1 as f64,
    ]
}

/// The gap of `spec`'s slide params, else Wayfire's.
fn gap_of(spec: Option<&TransitionSpec>) -> f64 {
    match spec.and_then(|spec| spec.params) {
        Some(EffectParams::Slide { gap_px }) => f64::from(gap_px),
        _ => f64::from(GAP),
    }
}

impl<G> Fx<G> {
    /// Output `switch.output` switched its group at `now`: its windows slide as `spec` says
    /// (its duration and curve, and the gap of its [`EffectParams::Slide`]; Wayfire's 20
    /// pixels without one), going on from a slide under way.
    pub(crate) fn slide(&mut self, switch: GroupSwitch, spec: &TransitionSpec, now: MonoTime) {
        let now = self.change(now);
        let gap = gap_of(Some(spec));
        let (across, down) = switch.cells;
        // The group shown before, from the one shown now.
        let before: Offset = Point::new(
            -(switch.size.w() + gap) * across as f64,
            -(switch.size.h() + gap) * down as f64,
        );
        let (duration, curve) = (spec.duration, spec.curve.clone());
        let under_way = self.slides.0.get(&switch.output).and_then(Timeline::latest);
        let (mut walls, view) = match under_way {
            Some(slide) => {
                let walls = slide
                    .walls
                    .iter()
                    .map(|(&id, &wall)| (id, wall.add(before)))
                    .collect();
                let velocity = slide.view.velocity(now);
                let velocity = if velocity.x().is_finite() && velocity.y().is_finite() {
                    velocity
                } else {
                    Offset::ZERO
                };
                let from = slide.view.sample(now).add(before);
                let view = Anim::continuing(from, velocity, Offset::ZERO, now, duration, curve);
                (walls, view)
            }
            None => (
                BTreeMap::new(),
                Anim::new(before, Offset::ZERO, now, duration, curve),
            ),
        };
        for id in switch.hidden {
            walls.entry(id).or_insert(before);
        }
        for id in switch.shown {
            walls.insert(id, Offset::ZERO);
        }
        for id in &switch.stays {
            walls.remove(id);
        }
        let slide = Slide {
            walls,
            view,
            end: now.checked_add(duration),
        };
        self.slides.change(switch.output, now, Some(slide));
    }

    /// Output `output` switched its group at `now` without a slide (at once, or by another
    /// effect): a slide under way there ends, and its windows are drawn where they are from
    /// then on.
    pub(crate) fn end_slide(&mut self, output: OutputId, now: MonoTime) {
        let now = self.change(now);
        if self
            .slides
            .0
            .get(&output)
            .and_then(Timeline::latest)
            .is_some()
        {
            self.slides.change(output, now, None);
        }
    }

    /// Window `id`'s declared group switch, if its latest change runs one that has not
    /// landed, ends at `now`: it is drawn where it rests (shown) or not at all (hidden), as a
    /// slide's windows are once a switch that does not slide ends it (J-6257).
    pub(crate) fn end_declared_switch(&mut self, id: WindowId, now: MonoTime) {
        let now = self.change(now);
        let switching = |step: &super::Step| {
            matches!(&step.motion, Motion::Declared(run)
                if run.kind() == Kind::GroupSwitch && !run.is_done(now))
        };
        let placed = self.placed.get(&(id, Place::Slide));
        if let Some(shows) = placed
            .and_then(|t| t.steps.back())
            .filter(|s| switching(s))
            .map(|s| s.shows)
        {
            self.push_placed(id, Place::Slide, now, shows, Motion::AtOnce);
        }
        let own = self.transitions.get(&id);
        if let Some(shows) = own
            .and_then(|t| t.steps.back())
            .filter(|s| switching(s))
            .map(|s| s.shows)
        {
            self.push_step(id, now, shows, Motion::AtOnce);
        }
    }

    /// Every default slide on the output at `output` that has not landed ends at `now` (a
    /// switch there that does not slide declared: as [`Fx::end_slide`] ends the built-in's):
    /// its windows are drawn where they rest, or not at all.
    pub(crate) fn end_declared_slides(&mut self, output: Rect<f64, GlobalLogical>, now: MonoTime) {
        let now = self.change(now);
        for (id, _) in self.default_slides_on(output, now) {
            self.end_declared_switch(id, now);
        }
    }

    /// Every default slide on the output at `output` that has not landed ends at `now` (the
    /// simulation's), beside whatever else its windows run: a declared group switch there
    /// that does not slide started, as the built-in wall ends when a switch fades. The
    /// windows they moved, and whether each was shown by its slide.
    pub(super) fn end_placed_slides(
        &mut self,
        output: Rect<f64, GlobalLogical>,
        now: MonoTime,
    ) -> Vec<(WindowId, bool)> {
        let ended = self.default_slides_on(output, now);
        for &(id, shows) in &ended {
            self.push_placed(id, Place::Slide, now, shows, Motion::AtOnce);
        }
        ended
    }

    /// The windows a default slide on the output at `output` moves at `now` (it has not
    /// landed), and whether each is shown by it.
    fn default_slides_on(
        &self,
        output: Rect<f64, GlobalLogical>,
        now: MonoTime,
    ) -> Vec<(WindowId, bool)> {
        self.placed
            .iter()
            .filter(|((_, place), _)| *place == Place::Slide)
            .filter_map(|(&(id, _), timeline)| {
                let step = timeline.steps.back()?;
                matches!(&step.motion, Motion::Declared(run)
                    if run.output() == output && !run.is_done(now))
                .then_some((id, step.shows))
            })
            .collect()
    }

    /// Window `id` left the output whose slide draws it at `now` (the window manager put it
    /// on another): it is drawn where it is from then on, and a later switch of that output
    /// does not take it; so does its default slide.
    pub(crate) fn detach_slide(&mut self, id: WindowId, now: MonoTime) {
        self.end_declared_switch(id, now);
        let now = self.change(now);
        let left: Vec<(OutputId, Slide)> = self
            .slides
            .0
            .iter()
            .filter_map(|(&output, timeline)| {
                let slide = timeline.latest()?;
                slide.walls.contains_key(&id).then(|| {
                    let mut slide = slide.clone();
                    slide.walls.remove(&id);
                    (output, slide)
                })
            })
            .collect();
        for (output, slide) in left {
            self.slides.change(output, now, Some(slide));
        }
    }

    /// Whether a window's latest change runs a declared group switch that has not landed at
    /// the simulation's time (the default package's slide under way).
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn declared_switch_under_way(&self) -> bool {
        let Some(now) = self.sim.now() else {
            return false;
        };
        self.transitions
            .values()
            .chain(self.placed.values())
            .any(|t| {
                matches!(t.steps.back().map(|step| &step.motion),
                Some(Motion::Declared(run)) if run.kind() == Kind::GroupSwitch && !run.is_done(now))
            })
    }

    /// When output `output`'s slide started (the simulation's time of its last switch), if
    /// it slides from its latest change on.
    #[cfg(test)]
    pub(crate) fn slide_started(&self, output: OutputId) -> Option<MonoTime> {
        let last = self.slides.0.get(&output)?.steps.back()?;
        last.slide.as_ref().map(|_| last.effective_at)
    }
}

impl Slides {
    /// Output `output`'s slide is `slide` from `now` (the simulation's time) on.
    fn change(&mut self, output: OutputId, now: MonoTime, slide: Option<Slide>) {
        let step = Step {
            effective_at: now,
            slide,
        };
        match self.0.get_mut(&output) {
            Some(timeline) => timeline.push(step),
            None => {
                self.0.insert(
                    output,
                    Timeline {
                        steps: VecDeque::from([step]),
                    },
                );
            }
        }
    }

    /// How far window `id` is drawn from where it rests at `target`, and whether it moves
    /// there; `None` if no slide draws it.
    pub(super) fn offset(&self, id: WindowId, target: MonoTime) -> Option<(Offset, bool)> {
        self.0.values().find_map(|timeline| {
            let slide = timeline.at(target)?;
            let wall = slide.walls.get(&id)?;
            let offset = wall.sub(slide.view.sample(target));
            Some((offset, !slide.view.is_done(target)))
        })
    }

    /// Whether `output`'s frame for `target` sees its slide as it was before a later change.
    pub(super) fn changes_after(&self, output: OutputId, target: MonoTime) -> bool {
        (self.0.get(&output)).is_some_and(|timeline| timeline.changes_after(target))
    }

    /// Whether a slide draws window `id` at `target`, before its end.
    pub(super) fn vanishing(&self, id: WindowId, target: MonoTime) -> bool {
        self.0.values().any(|timeline| {
            timeline
                .at(target)
                .is_some_and(|slide| slide.walls.contains_key(&id) && !slide.view.is_done(target))
        })
    }

    /// Window `id` is gone.
    pub(super) fn forget(&mut self, id: WindowId) {
        for timeline in self.0.values_mut() {
            for slide in timeline.steps.iter_mut().filter_map(|s| s.slide.as_mut()) {
                slide.walls.remove(&id);
            }
        }
    }

    /// Output `output` went: its slide with it.
    pub(super) fn output_gone(&mut self, output: OutputId) {
        self.0.remove(&output);
    }

    /// The simulation stepped to `to`: the changes of the slides are kept a while past
    /// their ends (or the changes after them), for the outputs whose frames sample before
    /// the simulation's time.
    pub(super) fn step(&mut self, to: MonoTime) {
        self.0.retain(|_, timeline| timeline.keep_visible(to));
    }

    /// The simulation jumped: every slide is at its end.
    pub(super) fn jump(&mut self) {
        self.0.clear();
    }
}

/// `rect` moved by `offset`; `rect` itself if that is not finite.
pub(super) fn moved(rect: Rect<f64, GlobalLogical>, offset: Offset) -> Rect<f64, GlobalLogical> {
    if offset == Offset::ZERO {
        return rect;
    }
    let origin = Point::new(rect.left() + offset.x(), rect.top() + offset.y());
    Rect::new(origin, rect.size()).unwrap_or(rect)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_anim::Curve;

    use super::*;
    use crate::fx::both_paths::{self, Driven, Path, driven, on_both_paths};
    use crate::fx::{EffectKind, TransitionChoice};
    use crate::wm::Desk;

    const OUTPUT: OutputId = OutputId(1);
    const OTHER: OutputId = OutputId(2);

    fn window(index: u32) -> WindowId {
        WindowId::from_parts(index, 0)
    }

    fn at_ms(ms: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_secs(1000) + Duration::from_millis(ms))
    }

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
        Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rectangle")
    }

    fn slide(ms: u64, gap: Option<u32>) -> TransitionSpec {
        TransitionSpec {
            effect: EffectKind::Slide,
            duration: Duration::from_millis(ms),
            curve: Curve::wf_linear(),
            params: gap.map(|gap_px| EffectParams::Slide { gap_px }),
        }
    }

    fn switch(cells: (i64, i64), hidden: &[u32], shown: &[u32]) -> GroupSwitch {
        GroupSwitch {
            output: OUTPUT,
            cells,
            size: Size::new(1280.0, 800.0).expect("a size"),
            hidden: hidden.iter().map(|&i| window(i)).collect(),
            shown: shown.iter().map(|&i| window(i)).collect(),
            stays: Vec::new(),
        }
    }

    /// fx on the test's path, its windows resting at the left edge as their changes start.
    fn quiet() -> Driven {
        driven(Fx::new(), left_edge())
    }

    /// Where window `id` resting at `rest` is drawn on `OUTPUT`'s frame for `target`.
    fn drawn(
        fx: &mut Fx,
        id: WindowId,
        rest: Rect<f64, GlobalLogical>,
        target: MonoTime,
    ) -> Rect<f64, GlobalLogical> {
        fx.begin_frame(OUTPUT, target);
        fx.sample(OUTPUT, id, rest, target).drawn
    }

    /// A window at the right edge of the 1280 px output, and one at its left edge.
    fn right_edge() -> Rect<f64, GlobalLogical> {
        rect(880.0, 100.0, 400.0, 300.0)
    }

    fn left_edge() -> Rect<f64, GlobalLogical> {
        rect(0.0, 100.0, 400.0, 300.0)
    }

    on_both_paths! {
    #[test]
    fn the_hidden_windows_slide_out_ahead_of_the_shown_ones_the_gap_apart() {
        let mut fx = quiet();
        let start = at_ms(0);
        fx.slide(switch((1, 0), &[1], &[2]), &slide(300, None), start);
        assert_eq!(fx.slide_started(OUTPUT), Some(start));

        let first = drawn(&mut fx, window(2), left_edge(), start);
        assert_eq!(
            first,
            rect(1300.0, 100.0, 400.0, 300.0),
            "a cell and the gap away"
        );
        let mid = at_ms(150);
        let old = drawn(&mut fx, window(1), right_edge(), mid);
        let new = drawn(&mut fx, window(2), left_edge(), mid);
        assert_eq!(old, rect(230.0, 100.0, 400.0, 300.0));
        assert_eq!(new.left() - old.right(), 20.0, "Wayfire's gap");
        assert!(fx.vanishing(window(1), mid));
        assert!(fx.needs_frame(OUTPUT));

        let end = at_ms(300);
        assert!(!fx.vanishing(window(1), end), "gone at the end");
        fx.begin_frame(OUTPUT, end);
        let last = fx.sample(OUTPUT, window(2), left_edge(), end);
        assert!(last.is_identity(), "{last:?}");
        assert!(!fx.needs_frame(OUTPUT), "the last frame asks for none");
    }
    }

    on_both_paths! {
    #[test]
    fn a_switch_down_slides_by_the_outputs_height_and_its_own_gap() {
        let mut fx = quiet();
        let start = at_ms(0);
        fx.slide(switch((0, 1), &[1], &[2]), &slide(300, Some(0)), start);
        let new = drawn(&mut fx, window(2), left_edge(), start);
        assert_eq!(new, rect(0.0, 900.0, 400.0, 300.0), "800 px down, no gap");
        let back = GroupSwitch {
            cells: (-2, -1),
            ..switch((0, 0), &[], &[])
        };
        let mut fx = quiet();
        fx.slide(
            GroupSwitch {
                shown: vec![window(3)],
                ..back
            },
            &slide(300, None),
            start,
        );
        let new = drawn(&mut fx, window(3), left_edge(), start);
        assert_eq!(
            new,
            rect(-2600.0, -720.0, 400.0, 300.0),
            "two cells left, one up"
        );
    }
    }

    on_both_paths! {
    #[test]
    fn the_windows_of_neither_group_stay() {
        let mut fx = quiet();
        let start = at_ms(0);
        fx.slide(switch((1, 0), &[1], &[2]), &slide(300, None), start);
        let mid = at_ms(150);
        fx.begin_frame(OUTPUT, mid);
        let taken = fx.sample(OUTPUT, window(3), left_edge(), mid);
        assert!(taken.is_identity(), "{taken:?}");
        assert!(!fx.vanishing(window(3), mid));
        fx.begin_frame(OTHER, mid);
        assert!(!fx.needs_frame(OTHER), "the other output draws no slide");
    }
    }

    on_both_paths! {
    #[test]
    fn a_switch_during_a_slide_goes_on_from_where_the_view_is() {
        let mut fx = quiet();
        fx.slide(switch((1, 0), &[1], &[2]), &slide(300, None), at_ms(0));
        let turn = at_ms(100);
        let before = [
            drawn(&mut fx, window(1), right_edge(), turn),
            drawn(&mut fx, window(2), left_edge(), turn),
        ];
        fx.slide(switch((1, 0), &[2], &[3]), &slide(300, None), turn);
        let after = [
            drawn(&mut fx, window(1), right_edge(), turn),
            drawn(&mut fx, window(2), left_edge(), turn),
        ];
        for (b, a) in before.iter().zip(&after) {
            assert!((b.left() - a.left()).abs() < 1e-6, "{b:?} {a:?}");
        }
        // The third group lies a cell right of the second.
        let third = drawn(&mut fx, window(3), left_edge(), turn);
        assert!(
            (third.left() - (after[1].left() + 1300.0)).abs() < 1e-6,
            "{third:?}"
        );
        assert!(fx.vanishing(window(1), turn) && fx.vanishing(window(2), turn));
        let end = at_ms(400);
        assert!(!fx.vanishing(window(1), end) && !fx.vanishing(window(2), end));
        assert_eq!(drawn(&mut fx, window(3), left_edge(), end), left_edge());
    }
    }

    on_both_paths! {
    /// A window a slide under way drew on the wall, taken along by the next switch, is
    /// drawn where it is from that switch on, not on the wall of the group it left.
    #[test]
    fn a_window_taken_along_during_a_slide_leaves_the_wall() {
        let mut fx = quiet();
        fx.slide(switch((1, 0), &[1], &[2]), &slide(300, None), at_ms(0));
        let turn = at_ms(100);
        let along = GroupSwitch {
            stays: vec![window(2)],
            ..switch((1, 0), &[], &[3])
        };
        fx.slide(along, &slide(300, None), turn);
        for target in [turn, at_ms(250), at_ms(400)] {
            assert_eq!(
                drawn(&mut fx, window(2), left_edge(), target),
                left_edge(),
                "{target:?}"
            );
            assert!(!fx.vanishing(window(2), target));
        }
        assert!(
            fx.vanishing(window(1), turn),
            "the rest of the wall slides on"
        );
    }
    }

    on_both_paths! {
    /// A switch at once (an explicit none, a fade) during a slide ends it on its output,
    /// not on another.
    #[test]
    fn a_switch_at_once_ends_the_slide() {
        let mut fx = quiet();
        fx.slide(switch((1, 0), &[1], &[2]), &slide(300, None), at_ms(0));
        let other = GroupSwitch {
            output: OTHER,
            ..switch((1, 0), &[3], &[4])
        };
        fx.slide(other, &slide(300, None), at_ms(0));
        let turn = at_ms(100);
        assert_ne!(drawn(&mut fx, window(2), left_edge(), turn), left_edge());
        fx.end_slide(OUTPUT, turn);
        for target in [turn, at_ms(250), at_ms(350)] {
            assert!(!fx.vanishing(window(1), target), "{target:?}");
            assert_eq!(
                drawn(&mut fx, window(2), left_edge(), target),
                left_edge(),
                "{target:?}"
            );
            assert!(!fx.needs_frame(OUTPUT), "{target:?}");
        }
        assert_eq!(fx.slide_started(OUTPUT), None);
        assert!(fx.vanishing(window(3), turn), "the other output slides on");
        assert!(fx.slide_started(OTHER).is_some());
    }
    }

    on_both_paths! {
    /// A frame for a target before a switch sees the slide as it was before it (ADR-006
    /// decision 8; Q2-2): an output whose frames lag the simulation draws the windows where
    /// the slide under way had them then, not where the switch took the view, and not the
    /// windows the switch brought; likewise before a switch at once.
    #[test]
    fn a_frame_before_a_switch_sees_the_slide_before_it() {
        let mut fx = quiet();
        fx.slide(switch((1, 0), &[1], &[2]), &slide(300, None), at_ms(0));
        let early = at_ms(50);
        let before = [
            drawn(&mut fx, window(1), right_edge(), early),
            drawn(&mut fx, window(2), left_edge(), early),
        ];
        let turn = at_ms(100);
        drawn(&mut fx, window(2), left_edge(), turn);
        fx.slide(switch((1, 0), &[2], &[3]), &slide(300, None), turn);
        let after = [
            drawn(&mut fx, window(1), right_edge(), early),
            drawn(&mut fx, window(2), left_edge(), early),
        ];
        assert_eq!(before, after);
        // The built-in wall is the output's: before the switch that brought window 3 it did
        // not hold it. A default slide is the window's: a frame before it sees where it starts
        // (J-6382), as before any window's first change.
        let brought = drawn(&mut fx, window(3), left_edge(), early);
        match both_paths::path() {
            Path::BuiltIn => assert_eq!(
                brought,
                left_edge(),
                "not on the wall before the switch that brought it"
            ),
            Path::Declared => assert_eq!(brought, drawn(&mut fx, window(3), left_edge(), turn)),
        }
        assert!(fx.vanishing(window(1), early));
        assert_eq!(fx.slide_started(OUTPUT), Some(turn));

        let still = at_ms(200);
        let sliding = drawn(&mut fx, window(3), left_edge(), at_ms(150));
        fx.end_slide(OUTPUT, still);
        assert_eq!(
            drawn(&mut fx, window(3), left_edge(), at_ms(150)),
            sliding,
            "a frame before the end sees the slide"
        );
        assert_eq!(drawn(&mut fx, window(3), left_edge(), still), left_edge());
        assert_eq!(fx.slide_started(OUTPUT), None);
    }
    }

    on_both_paths! {
    /// A switch back soon after a slide, told while another output's latest frame lies past this
    /// one's next: that one, before the switch, asks for the frame that sees it slide.
    #[test]
    fn a_frame_before_a_switch_asks_for_the_one_that_sees_it() {
        let mut fx = quiet();
        fx.slide(switch((1, 0), &[1], &[2]), &slide(100, None), at_ms(0));
        drawn(&mut fx, window(2), left_edge(), at_ms(112));
        fx.begin_frame(OTHER, at_ms(133));
        let rests = !fx.needs_frame(OUTPUT) && !fx.needs_frame(OTHER);
        assert!(rests);

        fx.slide(switch((-1, 0), &[2], &[1]), &slide(300, None), at_ms(120));

        drawn(&mut fx, window(1), left_edge(), at_ms(128));
        assert!(fx.needs_frame(OUTPUT));
        let sliding = drawn(&mut fx, window(1), left_edge(), at_ms(133));
        let start = rect(-1300.0, 100.0, 400.0, 300.0);
        assert_eq!(sliding, start);
        assert!(fx.needs_frame(OUTPUT));
        let end = drawn(&mut fx, window(1), left_edge(), at_ms(433));
        assert_eq!(end, left_edge());
        assert!(!fx.needs_frame(OUTPUT), "the last frame asks for none");
    }
    }

    on_both_paths! {
    /// A window that left the slide's output during the slide (Q2-3) is drawn where it is
    /// from then on (frames before see it slide), and a later switch of that output does not
    /// take it.
    #[test]
    fn a_window_detached_from_a_slide_rests_from_then_on() {
        let mut fx = quiet();
        fx.slide(switch((1, 0), &[1], &[2]), &slide(300, None), at_ms(0));
        let early = at_ms(50);
        let sliding = drawn(&mut fx, window(2), left_edge(), early);
        assert_ne!(sliding, left_edge());
        let moved = at_ms(100);
        fx.detach_slide(window(2), moved);
        assert_eq!(drawn(&mut fx, window(2), left_edge(), early), sliding);
        for target in [moved, at_ms(150)] {
            assert_eq!(drawn(&mut fx, window(2), left_edge(), target), left_edge());
            assert!(!fx.vanishing(window(2), target));
        }
        assert!(fx.vanishing(window(1), moved), "the rest slides on");
        fx.slide(switch((-1, 0), &[], &[1]), &slide(300, None), at_ms(150));
        for target in [at_ms(150), at_ms(300)] {
            assert_eq!(drawn(&mut fx, window(2), left_edge(), target), left_edge());
        }
    }
    }

    on_both_paths! {
    /// An output that went takes its slide with it: the windows moved off it rest.
    #[test]
    fn an_output_gone_takes_its_slide_with_it() {
        let mut fx = quiet();
        fx.slide(switch((1, 0), &[1], &[2]), &slide(300, None), at_ms(0));
        fx.output_gone(OUTPUT);
        let mid = at_ms(150);
        assert_eq!(drawn(&mut fx, window(2), left_edge(), mid), left_edge());
        assert!(!fx.vanishing(window(1), mid));
    }
    }

    on_both_paths! {
    /// A window that closes during a slide leaves its ghost where the slide drew it then
    /// (Q3-3), not where the window rests.
    #[test]
    fn a_window_closed_during_a_slide_leaves_its_ghost_where_it_was_drawn() {
        let mut fx = quiet();
        fx.slide(switch((1, 0), &[1], &[2]), &slide(300, None), at_ms(0));
        let mid = at_ms(150);
        let at = drawn(&mut fx, window(2), left_edge(), mid);
        assert_ne!(at, left_edge());
        let fade = TransitionChoice::Animate(TransitionSpec {
            effect: EffectKind::Fade,
            duration: Duration::from_millis(200),
            curve: Curve::wf_linear(),
            params: None,
        });
        let ghost = fx
            .close(window(2), left_edge(), left_edge(), &fade, mid)
            .expect("a ghost");
        fx.forget(window(2));
        fx.give_ghost_image(ghost, Some(()));
        fx.begin_frame(OUTPUT, mid);
        let everywhere = rect(-5000.0, -5000.0, 10000.0, 10000.0);
        let drawn: Vec<_> = fx
            .ghosts(OUTPUT, Desk::Monitors, &everywhere, mid, true)
            .iter()
            .map(|g| g.drawn)
            .collect();
        assert_eq!(drawn, [at]);
    }
    }

    on_both_paths! {
    #[test]
    fn a_jump_puts_a_slide_at_its_end() {
        let mut fx = quiet();
        fx.slide(switch((1, 0), &[1], &[2]), &slide(300, None), at_ms(0));
        fx.woke();
        let next = at_ms(100);
        fx.begin_frame(OUTPUT, next);
        assert!(!fx.vanishing(window(1), next));
        assert!(
            fx.sample(OUTPUT, window(2), left_edge(), next)
                .is_identity()
        );
        assert!(!fx.needs_frame(OUTPUT));
    }
    }

    on_both_paths! {
    #[test]
    fn a_window_that_went_is_not_slid() {
        let mut fx = quiet();
        fx.slide(switch((1, 0), &[1], &[2]), &slide(300, None), at_ms(0));
        fx.forget(window(1));
        fx.forget(window(2));
        let mid = at_ms(150);
        assert!(!fx.vanishing(window(1), mid));
        assert_eq!(drawn(&mut fx, window(2), left_edge(), mid), left_edge());
    }
    }
}
