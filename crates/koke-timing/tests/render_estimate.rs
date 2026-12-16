// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 tests of `RenderEstimate` (m5a-plan 5 章 T1, 4.7; ADR-006's M5a addendum, 2–4): the
//! window, its cuts, the frames that do not enter it, and the classes.

use std::time::Duration;

use koke_time::MonoTime;
use koke_timing::{
    COLD_BELOW, CostClass, Cut, ESTIMATE_MARGIN, ESTIMATE_WINDOW, FrameSample, GpuSample, IDLE_CUT,
    NoEstimate, PathKinds, RenderEstimate, UNTRUSTED_RUN,
};

const MS: Duration = Duration::from_millis(1);
/// The frames' starts are this far apart: 144 Hz.
const PERIOD: Duration = Duration::from_nanos(6_944_444);

fn at(t: Duration) -> MonoTime {
    MonoTime::from_since_origin(t)
}

/// The start of the `n`-th frame (from 0), 1 s in.
fn start(n: u32) -> MonoTime {
    at(Duration::from_secs(1) + PERIOD * n)
}

/// Frame `n` of `class`: `cpu` ms of CPU and `gpu` ms of GPU, no heavy path.
fn measured(class: CostClass, n: u32, cpu: f64, gpu: f64) -> FrameSample {
    FrameSample {
        class,
        started: start(n),
        cpu: MS.mul_f64(cpu),
        gpu: GpuSample::Measured {
            submit_to_done: MS.mul_f64(gpu),
            waited_in_cpu: Duration::ZERO,
        },
        kinds: PathKinds::NONE,
    }
}

fn with_gpu(sample: FrameSample, gpu: GpuSample) -> FrameSample {
    FrameSample { gpu, ..sample }
}

/// An estimate fed `n` composite frames of 1 ms CPU and 2 ms GPU from frame 0.
fn fed(n: u32) -> RenderEstimate {
    let mut e = RenderEstimate::default();
    for i in 0..n {
        e.push(measured(CostClass::Composite, i, 1.0, 2.0));
    }
    e
}

/// The constants of the plan (3 の 17, 4.7).
#[test]
fn the_window_holds_60_is_cold_below_30_and_adds_1_ms() {
    assert_eq!(ESTIMATE_WINDOW, 60);
    assert_eq!(COLD_BELOW, 30);
    assert_eq!(UNTRUSTED_RUN, 4);
    assert_eq!(IDLE_CUT, Duration::from_millis(250));
    assert_eq!(ESTIMATE_MARGIN, MS, "the replay's choice (tests/replay.rs)");
}

/// 29 frames are cold; the 30th makes the estimate: the largest cost and the margin.
#[test]
fn a_window_of_29_is_cold_and_of_30_estimates() {
    let e = fed(29);
    assert_eq!(
        e.estimate(CostClass::Composite, start(29)),
        Err(NoEstimate::Cold)
    );
    let e = fed(30);
    assert_eq!(
        e.estimate(CostClass::Composite, start(30)),
        Ok(3 * MS + ESTIMATE_MARGIN)
    );
}

/// The estimate is the largest cost of the last 60 frames: a slow frame counts until 60
/// frames came after it.
#[test]
fn the_largest_of_the_last_60_frames() {
    let mut e = RenderEstimate::new(Duration::ZERO);
    e.push(measured(CostClass::Composite, 0, 1.0, 4.0));
    for i in 1..60 {
        e.push(measured(CostClass::Composite, i, 1.0, 2.0));
    }
    assert_eq!(e.estimate(CostClass::Composite, start(60)), Ok(5 * MS));
    e.push(measured(CostClass::Composite, 60, 1.0, 2.0));
    assert_eq!(e.estimate(CostClass::Composite, start(61)), Ok(3 * MS));
}

/// The cost is the CPU's time and the GPU's, less the CPU's wait for the GPU (counted
/// once); a frame without GPU work costs its CPU time; pending and unknown cost nothing
/// known, not zero.
#[test]
fn the_cost_is_the_cpu_and_the_gpu_less_the_wait() {
    let sample = measured(CostClass::Composite, 0, 2.0, 3.0);
    assert_eq!(sample.cost(), Some(5 * MS));
    let waited = with_gpu(
        sample,
        GpuSample::Measured {
            submit_to_done: 3 * MS,
            waited_in_cpu: MS,
        },
    );
    assert_eq!(waited.cost(), Some(4 * MS));
    assert_eq!(with_gpu(sample, GpuSample::NoWork).cost(), Some(2 * MS));
    assert_eq!(with_gpu(sample, GpuSample::Pending).cost(), None);
    assert_eq!(with_gpu(sample, GpuSample::Unknown).cost(), None);
}

/// `Pending` and `Unknown` frames do not enter the window (they are no frames of zero cost):
/// 29 measured frames and 3 unknown ones are still cold, and a 30th measured one estimates
/// from the measured ones alone.
#[test]
fn pending_and_unknown_frames_do_not_enter_the_window() {
    let mut e = RenderEstimate::new(Duration::ZERO);
    for i in 0..29 {
        e.push(measured(CostClass::Composite, i, 1.0, 2.0));
    }
    for (i, gpu) in [GpuSample::Pending, GpuSample::Unknown, GpuSample::Pending]
        .into_iter()
        .enumerate()
    {
        let n = 29 + i as u32;
        e.push(with_gpu(measured(CostClass::Composite, n, 0.1, 0.0), gpu));
    }
    assert_eq!(
        e.estimate(CostClass::Composite, start(32)),
        Err(NoEstimate::Cold)
    );
    e.push(measured(CostClass::Composite, 32, 1.0, 2.0));
    assert_eq!(e.estimate(CostClass::Composite, start(33)), Ok(3 * MS));
}

/// Four frames in a row without a GPU time make the estimate untrusted, whatever their
/// class; three do not, and a measured frame (or one without GPU work) ends the run.
#[test]
fn four_frames_in_a_row_without_a_gpu_time_are_untrusted() {
    for gpu in [GpuSample::Pending, GpuSample::Unknown] {
        let mut e = fed(40);
        for i in 0..3 {
            e.push(with_gpu(
                measured(CostClass::Scanout, 40 + i, 1.0, 0.0),
                gpu,
            ));
        }
        assert!(e.estimate(CostClass::Composite, start(43)).is_ok());
        e.push(with_gpu(measured(CostClass::Composite, 43, 1.0, 0.0), gpu));
        assert_eq!(
            e.estimate(CostClass::Composite, start(44)),
            Err(NoEstimate::Untrusted)
        );
        assert_eq!(
            e.estimate(CostClass::Scanout, start(44)),
            Err(NoEstimate::Untrusted)
        );
        e.push(measured(CostClass::Composite, 44, 1.0, 2.0));
        assert!(e.estimate(CostClass::Composite, start(45)).is_ok());
        for i in 0..3 {
            e.push(with_gpu(
                measured(CostClass::Composite, 45 + i, 1.0, 0.0),
                gpu,
            ));
        }
        e.push(with_gpu(
            measured(CostClass::CursorOnly, 48, 1.0, 0.0),
            GpuSample::NoWork,
        ));
        assert!(
            e.estimate(CostClass::Composite, start(49)).is_ok(),
            "a frame without GPU work is no frame without a GPU time"
        );
    }
}

/// A frame without GPU work is not unknown: it enters its class's window at its CPU time.
#[test]
fn no_work_is_not_unknown() {
    let mut e = RenderEstimate::new(Duration::ZERO);
    for i in 0..30 {
        e.push(with_gpu(
            measured(CostClass::CursorOnly, i, 0.25, 0.0),
            GpuSample::NoWork,
        ));
    }
    assert_eq!(e.estimate(CostClass::CursorOnly, start(30)), Ok(MS / 4));
}

/// Each class has its own window: composite frames say nothing of cursor-only ones.
#[test]
fn each_class_has_its_own_window() {
    let mut e = fed(30);
    for i in 0..30 {
        e.push(measured(CostClass::Scanout, 30 + i, 0.5, 0.25));
    }
    let now = start(60);
    assert_eq!(
        e.estimate(CostClass::Composite, now),
        Ok(3 * MS + ESTIMATE_MARGIN)
    );
    assert_eq!(
        e.estimate(CostClass::Scanout, now),
        Ok(MS * 3 / 4 + ESTIMATE_MARGIN)
    );
    assert_eq!(
        e.estimate(CostClass::CursorOnly, now),
        Err(NoEstimate::Cold)
    );
}

/// A mode change, a rebuild and a change of the applied VRR cut every window (m5a-plan 3 の
/// 17; m5a-tables V-E9): the estimate is cold until 30 frames came after the cut.
#[test]
fn a_cut_empties_every_window() {
    for why in [Cut::ModeChanged, Cut::Rebuilt, Cut::VrrChanged] {
        let mut e = fed(40);
        for i in 0..40 {
            e.push(measured(CostClass::Scanout, 40 + i, 0.5, 0.0));
        }
        e.cut(why);
        assert_eq!(e.last_cut(), Some(why));
        for class in [CostClass::Composite, CostClass::Scanout] {
            assert_eq!(
                e.estimate(class, start(80)),
                Err(NoEstimate::Cold),
                "{why:?}"
            );
        }
        for i in 0..30 {
            e.push(measured(CostClass::Composite, 80 + i, 1.0, 1.0));
        }
        assert_eq!(
            e.estimate(CostClass::Composite, start(110)),
            Ok(2 * MS + ESTIMATE_MARGIN)
        );
    }
}

/// No render for longer than 250 ms makes the estimate cold at once, and the next frame
/// pushed cuts the windows; 250 ms exactly does not.
#[test]
fn a_gap_of_more_than_250_ms_cuts() {
    let e = fed(40);
    let last = start(39);
    let after = |d: Duration| last.checked_add(d).unwrap();
    assert!(e.estimate(CostClass::Composite, after(IDLE_CUT)).is_ok());
    assert_eq!(
        e.estimate(
            CostClass::Composite,
            after(IDLE_CUT + Duration::from_nanos(1))
        ),
        Err(NoEstimate::Cold)
    );

    let mut e = fed(40);
    let late = FrameSample {
        started: after(IDLE_CUT + MS),
        ..measured(CostClass::Composite, 0, 1.0, 2.0)
    };
    e.push(late);
    assert_eq!(e.last_cut(), Some(Cut::Idle));
    assert_eq!(
        e.estimate(CostClass::Composite, after(IDLE_CUT + 2 * MS)),
        Err(NoEstimate::Cold),
        "one frame after the cut"
    );

    let mut e = fed(40);
    e.push(FrameSample {
        started: after(IDLE_CUT),
        ..measured(CostClass::Composite, 0, 1.0, 2.0)
    });
    assert_eq!(e.last_cut(), None);
}

/// A frame using a heavy path that no frame of its class's window used is not covered (its
/// start is at once, `NewPathKind`); once one did, it is, until a cut.
#[test]
fn the_window_covers_the_heavy_paths_its_frames_used() {
    let mut e = fed(30);
    let layer_post = PathKinds::LAYER | PathKinds::POST;
    assert!(e.covers(CostClass::Composite, PathKinds::NONE));
    assert!(!e.covers(CostClass::Composite, PathKinds::LAYER));
    e.push(FrameSample {
        kinds: PathKinds::LAYER,
        ..measured(CostClass::Composite, 30, 1.0, 3.0)
    });
    assert!(e.covers(CostClass::Composite, PathKinds::LAYER));
    assert!(!e.covers(CostClass::Composite, layer_post));
    assert!(!e.covers(CostClass::Scanout, PathKinds::LAYER));
    e.push(FrameSample {
        kinds: PathKinds::POST | PathKinds::SNAPSHOT,
        ..measured(CostClass::Composite, 31, 1.0, 3.0)
    });
    assert!(e.covers(CostClass::Composite, layer_post));
    assert!(!e.covers(CostClass::Composite, PathKinds::MIP_GEN));
    e.push(FrameSample {
        kinds: PathKinds::MIP_GEN,
        ..with_gpu(
            measured(CostClass::Composite, 32, 1.0, 0.0),
            GpuSample::Unknown,
        )
    });
    assert!(
        !e.covers(CostClass::Composite, PathKinds::MIP_GEN),
        "a frame without a GPU time covers nothing"
    );
    e.cut(Cut::Rebuilt);
    assert!(!e.covers(CostClass::Composite, PathKinds::LAYER));
}

/// The color paths (m5b-plan E3, 6.4) are heavy paths of their own: a frame that decodes a
/// surface, samples a YCbCr one, adapts a window or tone-maps a capture is not covered by a
/// window whose frames did none of that, nor one of them by a window that did another.
#[test]
fn the_window_covers_the_color_paths_its_frames_used() {
    let color = [
        PathKinds::DECODE,
        PathKinds::YUV,
        PathKinds::ADAPT,
        PathKinds::TONE_MAP,
    ];
    let all = [
        PathKinds::SNAPSHOT,
        PathKinds::LAYER,
        PathKinds::MIP_GEN,
        PathKinds::POST,
    ]
    .into_iter()
    .chain(color);
    let mut seen = PathKinds::NONE;
    for kind in all {
        assert!(!seen.contains(kind), "{kind:?} is a kind of its own");
        seen = seen | kind;
    }
    let mut e = fed(30);
    for (n, kind) in color.into_iter().enumerate() {
        assert!(!e.covers(CostClass::Composite, kind), "{kind:?}");
        e.push(FrameSample {
            kinds: kind,
            ..measured(CostClass::Composite, 30 + n as u32, 1.0, 3.0)
        });
        assert!(e.covers(CostClass::Composite, kind), "{kind:?}");
    }
    assert!(e.covers(
        CostClass::Composite,
        PathKinds::DECODE | PathKinds::YUV | PathKinds::ADAPT | PathKinds::TONE_MAP
    ));
    assert!(!e.covers(CostClass::Scanout, PathKinds::DECODE));
}

/// The GPU's time of a frame counts from its submission to the completion the CPU saw
/// (J-2201; m5a-plan 4.7): the time its submission queued behind other work is part of it.
/// Without a completion seen it is the passes (the times of the GPU alone), and a completion
/// seen sooner than the passes could have run (or before the submission) counts the passes.
#[test]
fn the_gpu_time_counts_from_the_submission_to_the_completion_seen() {
    let submitted = start(0);
    let passes = MS.mul_f64(0.14);
    let seen = |ms: f64| Some(submitted.checked_add(MS.mul_f64(ms)).expect("a time"));
    let gpu = |sample| match sample {
        GpuSample::Measured {
            submit_to_done,
            waited_in_cpu,
        } => {
            assert_eq!(waited_in_cpu, Duration::ZERO);
            submit_to_done
        }
        other => panic!("not measured: {other:?}"),
    };
    assert_eq!(
        gpu(GpuSample::measured(submitted, passes, seen(1.3))),
        MS.mul_f64(1.3),
        "the queue's wait counts"
    );
    assert_eq!(gpu(GpuSample::measured(submitted, passes, None)), passes);
    assert_eq!(
        gpu(GpuSample::measured(submitted, passes, seen(0.1))),
        passes
    );
    let before = at(submitted.since_origin() - MS);
    assert_eq!(
        gpu(GpuSample::measured(submitted, passes, Some(before))),
        passes
    );
}

/// The estimate of frames whose GPU work waited in the queue covers the wait: 30 frames of
/// 0.5 ms of CPU and 0.14 ms of passes, each seen complete 1.3 ms after its submission,
/// estimate 1.8 ms and the margin, not 0.64 ms and the margin.
#[test]
fn the_estimate_covers_the_queues_wait() {
    let mut e = RenderEstimate::default();
    for n in 0..30 {
        let started = start(n);
        let cpu = MS.mul_f64(0.5);
        let submitted = started.checked_add(cpu).expect("a time");
        let seen = submitted.checked_add(MS.mul_f64(1.3));
        e.push(FrameSample {
            class: CostClass::Composite,
            started,
            cpu,
            gpu: GpuSample::measured(submitted, MS.mul_f64(0.14), seen),
            kinds: PathKinds::NONE,
        });
    }
    assert_eq!(
        e.estimate(CostClass::Composite, start(30)),
        Ok(MS.mul_f64(1.8) + ESTIMATE_MARGIN)
    );
}
