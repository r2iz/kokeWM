// SPDX-License-Identifier: GPL-3.0-or-later
//! grid's crossfade in the headless mode on the real GPU (m4-plan E11, 4.7): the runtime draws
//! a window that the policy places with a crossfade from a snapshot of its old contents and
//! its raw layer, named for each frame (`Runtime::scene_at`); a device loss while it runs ends
//! it (its old contents cannot be made again), and the window shows as it is where it went.

use std::time::Duration;

use koke_geom::{Point, Rect};
use koke_gpu::census_keys::{DEVICES, IMAGE_LAYER, IMAGE_SNAPSHOT};
use koke_gpu::testing::GpuTestEnv;
use koke_render::reference::Image8;
use koke_resource::census::CensusKey;

use super::{Session, WINDOW, only_window};
use crate::app::ipc::IpcTarget as _;
use crate::app::policy::bridge::Effect;
use crate::app::transitions::{
    Animation, AnimationCurve, AnimationEffect, TransitionChoice, TransitionTarget,
};
use crate::testkit::client::TestClient;
use crate::wm::ops::WmOp;

/// The census count of `key`, after the idle maintenance gave back what it could.
fn count(s: &mut Session, key: CensusKey) -> u64 {
    s.app.runtime.maintain_for_test().expect("maintain");
    s.app.runtime.state().census().snapshot().count(key)
}

/// Iterates `n` times.
fn iterate_n(s: &mut Session, client: &mut TestClient, n: usize) {
    for _ in 0..n {
        s.iterate(Some(client));
    }
}

/// The white pixels of `image` in the `WINDOW`-sized rectangle at (`x`, `y`).
fn white_at(image: &Image8, x: u32, y: u32) -> usize {
    let (w, h) = (WINDOW.0 as u32, WINDOW.1 as u32);
    (y..y + h)
        .flat_map(|row| (x..x + w).map(move |col| (col, row)))
        .filter(|&(col, row)| image.rgba(col, row)[..3] == [255; 3])
        .count()
}

/// m4-plan E11 and 4.7: a device loss while a window cross-fades to its new place ends the
/// crossfade: the rebuild keeps one device, no snapshot and no layer of the old device stay
/// leased, and the window shows whole where it went (nothing at its old place).
#[test]
fn a_device_loss_ends_the_crossfades() {
    let env = GpuTestEnv::new("a_device_loss_ends_the_crossfades");
    let second = env.second_device();
    let mut s = Session::start(&env, &["--debug-allow-gpu-lost"]);
    let mut client = s.connect();
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let _toplevel = s.map_white_window(&mut client);
    let id = only_window(&s);
    let rect = s.app.runtime.state().windows().rect(id).expect("its frame");
    let to = Rect::new(Point::new(160.0, 120.0), rect.size()).expect("the new place");

    s.app.runtime.state_mut().apply_batch(vec![
        Effect::Transition(
            TransitionTarget::Resize(id),
            TransitionChoice::Declared(Animation {
                effect: AnimationEffect::Crossfade,
                duration: Duration::from_secs(5),
                curve: AnimationCurve::Linear,
            }),
        ),
        Effect::Wm(WmOp::Place(id, to)),
    ]);
    iterate_n(&mut s, &mut client, 5);
    assert_eq!(count(&mut s, IMAGE_SNAPSHOT), 1, "the old contents");
    assert!(count(&mut s, IMAGE_LAYER) >= 1, "the window's layer");
    let moving = s.screen(0, &second);
    assert!(
        white_at(&moving, 160, 120) < WINDOW.0 as usize * WINDOW.1 as usize,
        "the window is not yet where it goes"
    );

    s.app.inject_gpu_lost();
    s.until(&mut client, "the device is rebuilt", |s, _| {
        s.app.recovery.rebuilds() == 1 || s.app.stop.is_stopping()
    });
    assert!(!s.app.stop.is_stopping(), "{:?}", s.app.stop.reason());
    s.until(&mut client, "a frame of the new device flips", |s, _| {
        s.app.recovery.deadline().is_none()
    });
    iterate_n(&mut s, &mut client, 5);
    let census = s.app.runtime.state().census().snapshot();
    assert_eq!(census.count(DEVICES), 1);
    assert_eq!(count(&mut s, IMAGE_SNAPSHOT), 0, "the crossfade ended");
    let after = s.screen(0, &second);
    assert_eq!(
        white_at(&after, 160, 120),
        WINDOW.0 as usize * WINDOW.1 as usize,
        "the window as it is where it went"
    );
    assert_eq!(white_at(&after, 0, 0), 0, "nothing at its old place");
    drop(client);
    s.end();
    drop(second);
    env.finish();
}
