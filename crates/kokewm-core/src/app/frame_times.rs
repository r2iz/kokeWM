// SPDX-License-Identifier: GPL-3.0-or-later
//! The latest frames of an output and the GPU pass times of their work (m3-plan Z3), for
//! `kokectl debug frames` and the GPU time budget: each frame is remembered by its id
//! (m5a-plan 4.10) with how its start was planned (m5a-plan 4.7, T2), and the times of its
//! GPU work, if it had any, are read by its point once that work is done (at its flip or
//! frame done, never waiting). A submission of captures without a frame is remembered by
//! its point alone.

use std::collections::VecDeque;

use koke_render::FrameTimes;
use koke_resource::retire::GpuPoint;
use koke_time::MonoTime;

use super::render_starts::FrameStart;
use crate::output::{FrameId, PresentedFrame};

/// How many frames an output remembers: about a second at 120 Hz.
pub(crate) const RECENT: usize = 120;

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
    /// The GPU work whose times were read since [`RecentFrames::take_settled`] (at most
    /// [`RECENT`], the latest), for the GPU time budget (`app::effects`).
    settled: VecDeque<SettledWork>,
}

impl RecentFrames {
    /// Remembers `frame`, which began rendering at `t_render` as `start` planned (if it
    /// was); the times of its GPU work are pending.
    pub(crate) fn queued(
        &mut self,
        frame: PresentedFrame,
        t_render: MonoTime,
        start: Option<FrameStart>,
    ) {
        self.push(RecentFrame {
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
                    frame: Some(FrameId(4)),
                    t_render: at(1),
                    gpu: None,
                    start: None,
                },
                RecentFrame {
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
