// SPDX-License-Identifier: GPL-3.0-or-later
//! The latest frames of an output and the GPU pass times of their work (m3-plan Z3), for
//! `kokectl debug frames` and the GPU time budget: each frame is remembered by its id
//! (m5a-plan 4.10) with how its start was planned (m5a-plan 4.7, T2), and the times of its
//! GPU work, if it had any, are read by its point once that work is done (at its flip or
//! frame done, never waiting). A submission of captures without a frame is remembered by
//! its point alone.

use std::collections::VecDeque;
use std::time::Duration;

use koke_render::FrameTimes;
use koke_resource::retire::GpuPoint;
use koke_time::MonoTime;

use super::render_starts::FrameStart;
use crate::output::{FrameId, PresentedFrame};

/// How many frames an output remembers: about a second at 120 Hz.
pub(crate) const RECENT: usize = 120;

// DRM may stamp the end of a VRR-extended vblank before scanout starts. This bound
// only rejects implausible timestamps, without clamping the kernel's estimate.
const MAX_FLIP_LEAD: Duration = Duration::from_millis(100);

/// One frame of an output, or a submission of captures without one, and what is known of
/// its GPU time.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct RecentFrame {
    /// The frame; `None` for captures submitted without a frame.
    pub(crate) frame: Option<FrameId>,
    pub(crate) t_render: MonoTime,
    /// Its GPU work; `None` for a frame the GPU did no work for.
    pub(crate) gpu: Option<GpuTimes>,
    /// How its start was planned, if it was.
    pub(crate) start: Option<FrameStart>,
    /// DRM presentation observations, independent of GPU work and scheduler estimates.
    pub(crate) timing: Option<Timing>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Timing {
    pub(crate) commit: Option<MonoTime>,
    pub(crate) submit: MonoTime,
    pub(crate) vrr: Option<bool>,
    pub(crate) flip: Flip,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Flip {
    Pending,
    Measured {
        at: MonoTime,
        interval: Option<Duration>,
    },
    NoTimestamp,
    InvalidOrder,
    Failed,
    Reset,
}

/// GPU work and what is known of its time.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct GpuTimes {
    pub(crate) point: GpuPoint,
    pub(crate) times: FrameTimes,
}

/// GPU work whose times were read ([`RecentFrames::take_settled`]).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct SettledWork {
    pub(crate) point: GpuPoint,
    pub(crate) t_render: MonoTime,
    pub(crate) times: FrameTimes,
}

/// The latest [`RECENT`] frames of an output, oldest first.
#[derive(Debug, Default)]
pub(crate) struct RecentFrames {
    frames: VecDeque<RecentFrame>,
    last_reset: Option<MonoTime>,
    last_flip: Option<(MonoTime, bool)>,
    /// The GPU work whose times were read since [`RecentFrames::take_settled`] (at most
    /// [`RECENT`], the latest), for the GPU time budget (`app::effects`).
    settled: VecDeque<SettledWork>,
}

impl RecentFrames {
    /// Records a real display submission. Only one flip per head can be pending.
    pub(crate) fn submitted(
        &mut self,
        frame: PresentedFrame,
        t_render: MonoTime,
        start: Option<FrameStart>,
        commit: Option<MonoTime>,
        submit: MonoTime,
    ) {
        if self.pending_timing().is_some() {
            self.flip_failed();
        }
        let commit = commit.filter(|&at| self.last_reset.is_none_or(|reset| at >= reset));
        let flip = if submit < t_render || commit.is_some_and(|at| at > t_render) {
            self.last_flip = None;
            Flip::InvalidOrder
        } else {
            Flip::Pending
        };
        self.push(RecentFrame {
            frame: Some(frame.id),
            t_render,
            gpu: frame.gpu_work.map(pending),
            start,
            timing: Some(Timing {
                commit,
                submit,
                flip,
                vrr: None,
            }),
        });
    }

    fn pending_timing(&mut self) -> Option<(FrameId, MonoTime, &mut Timing)> {
        let frame = self.frames.iter_mut().rev().find(|f| f.frame.is_some())?;
        let timing = frame.timing.as_mut()?;
        (timing.flip == Flip::Pending).then_some((frame.frame?, frame.t_render, timing))
    }

    /// The flip may occur inside the present call, before its return is recorded.
    pub(crate) fn flipped(
        &mut self,
        id: FrameId,
        stamp: Option<MonoTime>,
        now: MonoTime,
        vrr: bool,
    ) {
        let previous = self.last_flip;
        let Some((pending, render, timing)) = self.pending_timing() else {
            return;
        };
        if pending != id {
            return;
        }
        timing.vrr = Some(vrr);
        timing.flip = match stamp {
            None => Flip::NoTimestamp,
            Some(at)
                if at < render
                    || now < timing.submit
                    || at.saturating_duration_since(now) > MAX_FLIP_LEAD
                    || previous.is_some_and(|(last, _)| at <= last) =>
            {
                Flip::InvalidOrder
            }
            Some(at) => Flip::Measured {
                at,
                interval: previous
                    .filter(|(_, mode)| *mode == vrr)
                    .and_then(|(last, _)| at.checked_duration_since(last)),
            },
        };
        self.last_flip = match timing.flip {
            Flip::Measured { at, .. } => Some((at, vrr)),
            _ => None,
        };
    }

    pub(crate) fn flip_failed(&mut self) {
        if let Some((_, _, timing)) = self.pending_timing() {
            timing.flip = Flip::Failed;
        }
        self.last_flip = None;
    }

    pub(crate) fn reset_timing(&mut self, now: MonoTime) {
        if let Some((_, _, timing)) = self.pending_timing() {
            timing.flip = Flip::Reset;
        }
        self.last_flip = None;
        self.last_reset = Some(now);
    }

    pub(crate) fn modeset(&mut self) {
        self.last_flip = None;
    }

    /// Remembers `frame`, which began rendering at `t_render` as `start` planned (if it
    /// was); the times of its GPU work are pending.
    pub(crate) fn queued(
        &mut self,
        frame: PresentedFrame,
        t_render: MonoTime,
        start: Option<FrameStart>,
    ) {
        self.push(RecentFrame {
            timing: None,
            frame: Some(frame.id),
            t_render,
            gpu: frame.gpu_work.map(pending),
            start,
        });
    }

    /// Remembers the captures submitted without a frame as `point`, which began rendering
    /// at `t_render`; their times are pending.
    pub(crate) fn captured(&mut self, point: GpuPoint, t_render: MonoTime) {
        self.push(RecentFrame {
            timing: None,
            frame: None,
            t_render,
            gpu: Some(pending(point)),
            start: None,
        });
    }

    fn push(&mut self, frame: RecentFrame) {
        if self.frames.len() == RECENT {
            self.frames.pop_front();
        }
        self.frames.push_back(frame);
    }

    /// Reads the times of the GPU work still pending with `read` (which never blocks).
    pub(crate) fn settle(&mut self, read: impl Fn(GpuPoint) -> FrameTimes) {
        for frame in &mut self.frames {
            let Some(gpu) = &mut frame.gpu else {
                continue;
            };
            if gpu.times == FrameTimes::Pending {
                gpu.times = read(gpu.point);
                if gpu.times != FrameTimes::Pending {
                    if self.settled.len() == RECENT {
                        self.settled.pop_front();
                    }
                    self.settled.push_back(SettledWork {
                        point: gpu.point,
                        t_render: frame.t_render,
                        times: gpu.times,
                    });
                }
            }
        }
    }

    /// The GPU work whose times were read since the last call, oldest first.
    pub(crate) fn take_settled(&mut self) -> Vec<SettledWork> {
        self.settled.drain(..).collect()
    }

    /// The frames, oldest first.
    pub(crate) fn frames(&self) -> impl Iterator<Item = &RecentFrame> {
        self.frames.iter()
    }
}

/// GPU work at `point` whose times are not read yet.
fn pending(point: GpuPoint) -> GpuTimes {
    GpuTimes {
        point,
        times: FrameTimes::Pending,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::time::Duration;

    use koke_render::{FrameTimes, PassTimes};
    use koke_resource::retire::GpuPoint;
    use koke_time::MonoTime;

    use super::{GpuTimes, RECENT, RecentFrame, RecentFrames, SettledWork};
    use crate::output::{FrameId, PresentedFrame};

    fn at(ms: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_millis(ms))
    }

    fn measured(scene_us: u64) -> FrameTimes {
        FrameTimes::Measured(PassTimes {
            scene: Duration::from_micros(scene_us),
            ..PassTimes::default()
        })
    }

    /// Frame `id`, drawn by the GPU as `point`.
    fn drawn(id: u64, point: u64) -> PresentedFrame {
        PresentedFrame {
            id: FrameId(id),
            gpu_work: Some(GpuPoint::new(point)),
        }
    }

    fn points(work: &[SettledWork]) -> Vec<u64> {
        work.iter().map(|w| w.point.get()).collect()
    }

    #[test]
    fn a_frame_is_pending_until_the_times_of_its_gpu_work_are_read() {
        let mut recent = RecentFrames::default();
        recent.queued(drawn(3, 7), at(10), None);
        assert_eq!(
            recent.frames().copied().collect::<Vec<_>>(),
            [RecentFrame {
                timing: None,
                frame: Some(FrameId(3)),
                t_render: at(10),
                gpu: Some(GpuTimes {
                    point: GpuPoint::new(7),
                    times: FrameTimes::Pending,
                }),
                start: None,
            }]
        );
        recent.settle(|_| FrameTimes::Pending);
        assert_eq!(
            recent.frames().next().unwrap().gpu.unwrap().times,
            FrameTimes::Pending
        );
        recent.settle(|point| measured(point.get()));
        assert_eq!(
            recent.frames().next().unwrap().gpu.unwrap().times,
            measured(7)
        );
    }

    /// P0 (m5a-plan 4.10): a frame without GPU work is remembered by its id; no time is
    /// read for it and it never settles (the budget counts GPU work only). Captures
    /// submitted without a frame are remembered by their point.
    #[test]
    fn a_frame_without_gpu_work_is_remembered_by_its_id_and_never_read() {
        let mut recent = RecentFrames::default();
        recent.queued(
            PresentedFrame {
                id: FrameId(4),
                gpu_work: None,
            },
            at(1),
            None,
        );
        recent.captured(GpuPoint::new(9), at(2));
        let asked = Cell::new(Vec::new());

        recent.settle(|point| {
            let mut a = asked.take();
            a.push(point.get());
            asked.set(a);
            FrameTimes::Unknown
        });

        assert_eq!(asked.take(), [9]);
        assert_eq!(
            recent.frames().copied().collect::<Vec<_>>(),
            [
                RecentFrame {
                    timing: None,
                    frame: Some(FrameId(4)),
                    t_render: at(1),
                    gpu: None,
                    start: None,
                },
                RecentFrame {
                    timing: None,
                    frame: None,
                    t_render: at(2),
                    gpu: Some(GpuTimes {
                        point: GpuPoint::new(9),
                        times: FrameTimes::Unknown,
                    }),
                    start: None,
                }
            ]
        );
        assert_eq!(
            recent.take_settled(),
            [SettledWork {
                point: GpuPoint::new(9),
                t_render: at(2),
                times: FrameTimes::Unknown,
            }]
        );
    }

    /// Settled times are kept: the device keeps only its latest submissions' times, so a
    /// frame is asked once.
    #[test]
    fn only_pending_frames_are_read_again() {
        let mut recent = RecentFrames::default();
        recent.queued(drawn(1, 1), at(1), None);
        recent.settle(|_| FrameTimes::Unknown);
        recent.queued(drawn(2, 2), at(2), None);
        let asked = Cell::new(Vec::new());
        recent.settle(|point| {
            let mut a = asked.take();
            a.push(point.get());
            asked.set(a);
            measured(2)
        });
        assert_eq!(asked.take(), [2]);
        let times: Vec<FrameTimes> = recent.frames().map(|f| f.gpu.unwrap().times).collect();
        assert_eq!(times, [FrameTimes::Unknown, measured(2)]);
    }

    /// Each frame's GPU work is handed out once when its times are read (for the GPU time
    /// budget), whoever read them; at most the latest [`RECENT`] wait.
    #[test]
    fn the_settled_frames_are_taken_once() {
        let mut recent = RecentFrames::default();
        recent.queued(drawn(1, 1), at(1), None);
        recent.queued(drawn(2, 2), at(2), None);
        recent.settle(|point| {
            if point.get() == 1 {
                measured(1)
            } else {
                FrameTimes::Pending
            }
        });
        assert_eq!(points(&recent.take_settled()), [1]);
        assert_eq!(points(&recent.take_settled()), Vec::<u64>::new());
        recent.settle(|_| FrameTimes::Unknown);
        assert_eq!(points(&recent.take_settled()), [2]);

        for i in 0..RECENT as u64 + 3 {
            recent.queued(drawn(10 + i, 10 + i), at(10 + i), None);
            recent.settle(|_| FrameTimes::Unknown);
        }
        let waiting = recent.take_settled();
        assert_eq!(waiting.len(), RECENT);
        assert_eq!(waiting[0].point, GpuPoint::new(13));
    }

    #[test]
    fn the_oldest_frames_are_forgotten() {
        let mut recent = RecentFrames::default();
        for i in 0..RECENT as u64 + 5 {
            recent.queued(drawn(i + 1, i), at(i), None);
        }
        assert_eq!(recent.frames().count(), RECENT);
        assert_eq!(recent.frames().next().unwrap().frame, Some(FrameId(6)));
    }
}

#[cfg(test)]
mod timing_tests {
    use super::{Flip, RecentFrames};
    use crate::output::{FrameId, PresentedFrame};
    use koke_time::MonoTime;
    use std::time::Duration;

    fn at(ms: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_millis(ms))
    }

    fn submit(head: &mut RecentFrames, id: u64, ms: u64) {
        let frame = PresentedFrame {
            id: FrameId(id),
            gpu_work: None,
        };
        head.submitted(frame, at(ms - 1), None, Some(at(ms - 2)), at(ms));
    }

    fn last(head: &RecentFrames) -> Flip {
        head.frames().filter_map(|f| f.timing).last().unwrap().flip
    }

    #[test]
    fn flips_are_per_output_and_frame_even_with_captures_and_idle() {
        use koke_resource::retire::GpuPoint;
        let (mut a, mut b) = (RecentFrames::default(), RecentFrames::default());
        submit(&mut a, 1, 3);
        submit(&mut b, 1, 4);
        a.captured(GpuPoint::new(1), at(4));
        a.flipped(FrameId(1), Some(at(5)), at(6), false);
        assert!(a.frames().last().unwrap().timing.is_none());
        assert_eq!(last(&b), Flip::Pending);
        b.flipped(FrameId(1), Some(at(7)), at(8), true);
        submit(&mut a, 2, 10003);
        a.flipped(FrameId(1), Some(at(10004)), at(10005), false);
        assert_eq!(last(&a), Flip::Pending);
        a.flipped(FrameId(2), Some(at(10005)), at(10006), false);
        assert!(
            matches!(last(&a), Flip::Measured { interval: Some(d), .. } if d == Duration::from_secs(10))
        );
        submit(&mut b, 2, 12);
        b.flipped(FrameId(2), Some(at(15)), at(16), true);
        assert!(
            matches!(last(&b), Flip::Measured { interval: Some(d), .. } if d == Duration::from_millis(8))
        );
        submit(&mut b, 3, 20);
        b.flipped(FrameId(3), Some(at(22)), at(23), false);
        assert!(matches!(last(&b), Flip::Measured { interval: None, .. }));
    }

    #[test]
    fn vblank_end_after_dispatch_and_flip_before_return_keep_the_interval_chain() {
        for vrr in [false, true] {
            let mut head = RecentFrames::default();
            for (id, submit_ms, stamp, dispatch, interval) in [
                (1, 4, 5, 6, None),
                (2, 10, 13, 12, Some(8)),
                (3, 22, 21, 23, Some(8)),
                (4, 28, 29, 30, Some(8)),
            ] {
                submit(&mut head, id, submit_ms);
                head.flipped(FrameId(id), Some(at(stamp)), at(dispatch), vrr);
                assert_eq!(
                    last(&head),
                    Flip::Measured {
                        at: at(stamp),
                        interval: interval.map(Duration::from_millis),
                    }
                );
            }
        }
    }

    #[test]
    fn invalid_flips_failures_and_reset_break_the_interval_chain() {
        let mut head = RecentFrames::default();
        for (stamp, expected) in [
            (Some(at(8)), Flip::InvalidOrder),
            (Some(at(113)), Flip::InvalidOrder),
            (None, Flip::NoTimestamp),
        ] {
            submit(&mut head, 1, 10);
            head.flipped(FrameId(1), stamp, at(12), false);
            assert_eq!(last(&head), expected);
        }
        submit(&mut head, 2, 15);
        head.flipped(FrameId(2), Some(at(16)), at(17), false);
        assert!(matches!(last(&head), Flip::Measured { interval: None, .. }));
        submit(&mut head, 3, 16);
        head.flipped(FrameId(3), Some(at(16)), at(18), false);
        assert_eq!(last(&head), Flip::InvalidOrder);
        submit(&mut head, 4, 20);
        head.flip_failed();
        head.flipped(FrameId(4), Some(at(21)), at(22), false);
        assert_eq!(last(&head), Flip::Failed);
        submit(&mut head, 5, 24);
        head.reset_timing(at(25));
        head.flipped(FrameId(5), Some(at(25)), at(26), false);
        assert_eq!(last(&head), Flip::Reset);
        submit(&mut head, 6, 26);
        let timing = head.frames().last().unwrap().timing.unwrap();
        assert_eq!(timing.commit, None, "the commit predates the reset");
        head.flipped(FrameId(6), Some(at(30)), at(31), false);
        assert!(matches!(last(&head), Flip::Measured { interval: None, .. }));
        head.reset_timing(at(32));
        submit(&mut head, 7, 35);
        head.flipped(FrameId(7), Some(at(36)), at(37), false);
        assert!(matches!(last(&head), Flip::Measured { interval: None, .. }));
    }

    #[test]
    fn invalid_submission_order_is_not_reported_as_a_completed_flip() {
        let mut head = RecentFrames::default();
        let frame = PresentedFrame {
            id: FrameId(1),
            gpu_work: None,
        };
        for (commit, render, submit) in [(5, 4, 6), (4, 6, 5)] {
            head.submitted(frame, at(render), None, Some(at(commit)), at(submit));
            head.flipped(frame.id, Some(at(7)), at(8), false);
            assert_eq!(last(&head), Flip::InvalidOrder);
        }
    }
}
