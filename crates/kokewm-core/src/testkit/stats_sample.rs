// SPDX-License-Identifier: GPL-3.0-or-later
//! A frame line of a TTY head's stats exactly as kokeWM writes it (`app::stats`), with every
//! field the writer can write set: the e2e's cross-check that the names `tty_report` reads
//! are the names kokeWM writes (`tty_report::names`; m5a-s9 3.3, J-1770) reads it.
//!
//! A field the writer gains makes [`FrameStats`]' literal here fail to build: set it, so that
//! the cross-check sees it.

use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::time::Duration;

use koke_render::FrameTimes;
use koke_resource::retire::GpuPoint;
use koke_time::MonoTime;
use koke_timing::{CostClass, Generation, Grid, Planned, Start};
use rustix::fs::{MemfdFlags, memfd_create};

use crate::app::stats::{
    CursorLine, FrameStats, PlaneLine, StartRecord, StatsOutcome, StatsWriter, VrrLine,
};
use crate::output::FrameId;
use crate::output::drm::InFence;

fn at(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(ms))
}

/// One line of output DP-2's stats, every field set, as kokeWM writes it (with its newline).
///
/// # Panics
/// If the line cannot be written to or read from memory.
pub fn tty_stats_line() -> String {
    let file = File::from(memfd_create("tty-stats-sample", MemfdFlags::CLOEXEC).expect("a memfd"));
    let mut writer = StatsWriter::from_file(file.try_clone().expect("the memfd again"))
        .for_output("DP-2")
        .expect("the head's writer");
    writer
        .write(&FrameStats {
            seq: 1,
            t_render: at(1000),
            t_commit: Some(at(1002)),
            t_frame_done: Some(at(1016)),
            t_gpu_done: Some(at(1004)),
            t_damage: Some(at(999)),
            outcome: StatsOutcome::Submitted,
            damage_px: Some(4096),
            age: Some(2),
            slot: Some(1),
            modifier: Some(0x0100_0000_0000_0009),
            ack: Some(7),
            work_at_done: Some(true),
            in_flight: Some(1),
            host_commit: Some(5),
            vblank_seq: Some(42),
            in_fence: Some(InFence::Pending),
            modeset: true,
            gpu_done: Some(true),
            frame: Some(FrameId(9)),
            point: Some(GpuPoint::new(9)),
            gpu: Some(FrameTimes::Unknown),
            t_client_commit: Some(at(998)),
            t_input: Some(at(997)),
            client_fence_wait: Some(Duration::from_micros(1500)),
            planes: Some(PlaneLine {
                primary_scanout: true,
                overlays: (1, 2),
                cursor: CursorLine::NotTaken("Unknown"),
            }),
            vrr: Some(VrrLine {
                desired: true,
                prepared: true,
                queued: false,
                applied: true,
            }),
            start: Some(StartRecord {
                planned: Planned {
                    target: at(1016),
                    start: Start::At(at(1000)),
                    overload: true,
                    generation: Generation::default(),
                },
                decided: at(995),
                class: CostClass::Composite,
                estimate: Some(Duration::from_millis(3)),
                grid: Grid::Fixed {
                    shown: Some(at(1009)),
                    refresh: Duration::from_nanos(6_944_444),
                },
            }),
            wakeups: 3,
        })
        .expect("the line written");
    let mut text = String::new();
    let mut file = file;
    file.seek(SeekFrom::Start(0)).expect("the memfd's start");
    file.read_to_string(&mut text).expect("the line read");
    text
}
