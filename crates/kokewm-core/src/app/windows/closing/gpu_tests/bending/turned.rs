// SPDX-License-Identifier: GPL-3.0-or-later
//! L3 of a window that a policy's own effect turns as it closes: its ghost is drawn as the live
//! window turned so is, its frame's glass blurring what lies behind it there, around the client
//! alone too.

use super::*;
use crate::app::State;
use crate::app::windows::closing::testing::close_turned;

const TURN: f32 = 0.3;

/// The largest difference of a channel across [`EDGE`] on row `y`.
fn contrast(image: &Image8, y: u32) -> u8 {
    let (a, b) = (image.rgba(EDGE as u32 - 1, y), image.rgba(EDGE as u32, y));
    (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0)
}

/// The row on which [`EDGE`] lies in the middle of the bar of window `id`, which is turned.
fn bars_row(state: &State, id: WindowId) -> u32 {
    let frame = state.windows().rect(id).expect("a frame");
    let map = state.window_projection(id).expect("a turn");
    let back = map.inverse().expect("a turn back");
    let off = |y: &u32| {
        let at = back.map(Point::new(f64::from(EDGE), f64::from(*y) + 0.5));
        at.map_or(f64::MAX, |at| (at.y() - frame.top() - 12.0).abs())
    };
    let rows = 0..DESK.1 as u32;
    let row = rows.min_by(|a, b| off(a).total_cmp(&off(b)));
    let row = row.expect("a row");
    assert!(off(&row) < 1.0, "the bar crosses the edge");
    row
}

#[test]
fn a_ghost_its_close_turns_keeps_the_blur_of_its_glass_on_the_gpu() {
    for under_client in [true, false] {
        let what = format!("closing-turned-glass-{under_client}");
        let mut gpu = desk(&what, Scale120::ONE);
        let mut client = gpu.fixture().connect().expect("a client");
        let behind = map_behind(&mut gpu, &mut client);
        let size = (WINDOW.0 as u32, WINDOW.1 as u32);
        let revision = glass_decoration(size, 6.0, Some(under_client), None);
        let (toplevel, id) = map_decorated(&mut gpu, &mut client, revision, AT);
        let fx = gpu.fixture().state_mut().fx_mut();
        fx.set_rotation(id, f64::from(TURN));
        let scene = scene_of(&mut gpu, MonotonicClock.now(), None);
        let live = shown(&mut gpu, &scene);
        let state = gpu.fixture().state_mut();
        let bar = bars_row(state, id);
        state.fx_mut().set_rotation(id, 0.0);
        close_turned(state, TURN);

        let start = close(&mut gpu, &mut client, toplevel);
        let scene = scene_of(&mut gpu, after(start, 40), None);
        assert_eq!(scene.ghosts.len(), 1, "{what}: its ghost");
        let ghost = shown(&mut gpu, &scene);
        assert_lies_as(&mut gpu, &what, &live, &ghost);
        let sharp = contrast(&ghost, 2);
        for (whose, image) in [("window", &live), ("ghost", &ghost)] {
            let blurred = contrast(image, bar);
            assert!(
                sharp > 0x80 && blurred < sharp / 4,
                "{what}: under the {whose}'s bar at {bar}: {blurred:#x} of {sharp:#x}"
            );
        }
        gpu.assert_corrected_once(&scene, &format!("{what}-corrected"));
        finish(gpu, client, &[toplevel, behind[1], behind[0]]);
    }
}
