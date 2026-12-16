// SPDX-License-Identifier: GPL-3.0-or-later
//! The CPU watch of the modes (m7-plan 4.11's L0 for the overview: a slow `frame` on 12
//! items): it stops a mode whose frames keep taking more than the share with items over the
//! line, once; the mode does not open again until a new revision or the reset.

use std::rc::Rc;

use super::super::check::DeclaredMode;
use super::super::mode::{Source, View};
use super::super::scene::Scene;
use super::super::watch::OverviewWatch;
use super::{Config, Ticking, at, free_node, parts, rect, state, template, window};
use crate::fx::cpu_watch::{StopReason, WatchKind};

fn mode(revision: u64) -> Rc<DeclaredMode> {
    Rc::new(
        DeclaredMode::check(
            4,
            revision,
            parts(
                Source::OutputWindows,
                vec![template(View::Window, true)],
                free_node(),
            ),
        )
        .expect("it checks"),
    )
}

/// 60 Hz frames of `mode` over 12 items, each unit taking `us` µs, until the watch stops it
/// (the frame's place) or `frames` pass.
fn run(watch: &mut OverviewWatch, mode: &Rc<DeclaredMode>, us: u64, frames: u64) -> Option<u64> {
    let items: Vec<_> = (0..12)
        .map(|n| window(n, [1.0, 0.0, 1.0, 0.0], rect(0.0, 0.0, 10.0, 10.0)))
        .collect();
    let mut scene = Scene::open(Rc::clone(mode), &Config::default());
    let meter = Ticking::new(us);
    for f in 0..frames {
        let t = at(10_000 + f * 1000 / 60);
        let measured = scene.evaluate(t, &state(), &items, &meter).measured;
        if let Some(stop) = watch.frame(t, scene.mode(), &measured) {
            assert_eq!(stop.declaration.kind, WatchKind::Overview);
            assert_eq!(
                (stop.declaration.id, stop.declaration.revision),
                (4, mode.revision)
            );
            assert_eq!(stop.reason, StopReason::Window);
            return Some(f);
        }
    }
    None
}

#[test]
fn a_slow_frame_program_on_12_items_is_stopped_and_comes_back_with_a_new_revision() {
    let mut watch = OverviewWatch::default();
    let slow = mode(1);
    // 20 µs a unit (over the line of 18.75): 8 units reach the share's 150 µs, the cut
    // leaves the other 5 items as they were; every frame is over.
    assert_eq!(
        run(&mut watch, &slow, 20, 120),
        Some(23),
        "the 24th frame stops it"
    );
    assert!(!watch.may_open(&slow));
    assert_eq!(watch.stops().len(), 1);
    assert_eq!(
        run(&mut watch, &slow, 20, 120),
        None,
        "stopped: no second stop"
    );

    let next = mode(2);
    assert!(watch.may_open(&next), "a new revision is watched afresh");
    assert_eq!(run(&mut watch, &next, 1, 240), None, "a cheap one runs on");
    assert!(watch.may_open(&next));
    assert!(
        watch.stops().is_empty(),
        "the newer revision's frames drop the old stop"
    );

    let mut again = OverviewWatch::default();
    assert_eq!(run(&mut again, &slow, 20, 120), Some(23));
    again.reset();
    assert!(again.may_open(&slow), "the reset brings it back");
}

/// Many cheap items do not stop a mode: the frame is over the share, but its units are under
/// the line (J-6180, J-6255).
#[test]
fn cheap_items_over_the_share_do_not_stop_a_mode() {
    let mut watch = OverviewWatch::default();
    let cheap = mode(1);
    // 15 µs a unit: 11 units to pass 150 µs, under the line each.
    assert_eq!(run(&mut watch, &cheap, 15, 240), None);
    assert!(watch.may_open(&cheap));
}
