// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (J-5905 (1), J-5999): a window of a tree the worker builds, resized at a real cadence (a
//! 144 Hz continuous resize: a loop and a new size every 6.9 ms), with a worker whose builds take
//! a real time ([`BUILD`], three such frames; the fake worker of `windows::tests` takes a job when
//! it is free and hands it back once the time passed). Its decoration lands within a small number
//! of frames during the resize ([`LANDS_WITHIN`]) and settles on the final size after it.

use std::time::Duration;

use koke_ui::WindowSize;

use super::{App, SIZE, wide};
use crate::app::ui::test_support::{declare, window};

/// A 144 Hz frame.
const FRAME: Duration = Duration::from_micros(6_944);
/// A build's time on the worker: three frames (the old loop tree's build on the worker takes
/// well under one in a release build, the largest tree's a few ms; J-5999).
const BUILD: Duration = Duration::from_micros(3 * 6_944);
/// The frames of the resize.
const RESIZE: usize = 144;
/// The most frames between two landings of the decoration during the resize, and before it
/// shows the final size after it (J-5999): a build, the frame its result is installed in and the
/// frame its next request waits for the worker to come free.
const LANDS_WITHIN: usize = 5;

/// The fake worker as a real one paces it: it takes the requests that wait once it is free, and
/// hands its job back [`BUILD`] after it took it.
struct Paced {
    since: Option<koke_time::MonoTime>,
}

impl Paced {
    fn step(&mut self, app: &App) {
        let now = app.now();
        if let Some(since) = self.since
            && now.saturating_duration_since(since) >= BUILD
        {
            app.worker.finish_started();
            self.since = None;
        }
        if self.since.is_none() && app.worker.requests() > 0 {
            app.worker.start();
            self.since = Some(now);
        }
    }
}

fn width(app: &App) -> Option<u32> {
    app.ui
        .revision(window(1))
        .map(|r| r.layout().window().width)
}

#[test]
fn a_worker_tree_lands_within_a_few_frames_of_a_144_hz_resize_and_settles_after_it() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(wide(300, 20)))]);
    app.map(1);
    let mut worker = Paced { since: None };
    for _ in 0..16 {
        app.run();
        worker.step(&app);
        app.clock.advance(FRAME);
    }
    assert_eq!(width(&app), Some(SIZE.width), "the first decoration");
    let mut since_landed = 0;
    let mut longest = 0;
    let mut shown = width(&app);
    let mut landings = 0;
    for frame in 0..RESIZE {
        let size = WindowSize {
            width: SIZE.width + 1 + frame as u32,
            ..SIZE
        };
        app.ui.resized(window(1), size);
        app.run();
        worker.step(&app);
        app.clock.advance(FRAME);
        since_landed += 1;
        if width(&app) != shown {
            shown = width(&app);
            landings += 1;
            longest = longest.max(since_landed);
            since_landed = 0;
        }
    }
    longest = longest.max(since_landed);
    assert!(
        longest <= LANDS_WITHIN,
        "the decoration landed {landings} times, {longest} frames apart at most"
    );
    let last = SIZE.width + RESIZE as u32;
    let settled = (1..=4 * LANDS_WITHIN).find(|_| {
        app.run();
        worker.step(&app);
        app.clock.advance(FRAME);
        width(&app) == Some(last)
    });
    println!(
        "a 144 Hz resize of {RESIZE} frames, builds of {BUILD:?}: the decoration landed \
         {landings} times, at most {longest} frames apart; the final size after {settled:?} frames"
    );
    assert!(
        settled.is_some_and(|frames| frames <= LANDS_WITHIN),
        "the final size after {settled:?} frames"
    );
}
