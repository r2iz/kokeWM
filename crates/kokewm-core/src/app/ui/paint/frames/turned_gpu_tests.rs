// SPDX-License-Identifier: GPL-3.0-or-later
//! L3 (feature `gpu-tests`, through `scripts/check-gpu.sh`): the UI decoration of a window that
//! is turned or tilted, read back by an independent device: its frame, cut out around the
//! client, meets the client and itself without a line, and its glass blurs what lies behind
//! the window where the turn puts it.

use koke_geom::{Point, Scale120};
use koke_time::Clock as _;
use koke_ui::{Backdrop, Color, Fill, Style};

use super::gpu_tests::{WINDOW, finish, framed_window, gradient, rgb};
use crate::app::clock::MonotonicClock;
use crate::app::effects::glass_tests::glass_decoration;
use crate::app::policy::bridge::Effect;
use crate::app::ui::paint::decorations::UiShows;
use crate::app::window_layers::bent::glass_gpu_tests as desk;
use crate::app::window_layers::bent::testing::rect;
use crate::fx::Tilt;
use crate::testkit::client::ShmContents;
use crate::testkit::gpu_fixture::GpuFixture;
use crate::testkit::user_shaders::{install, thinning};
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The turns: in the output's plane, and out of it.
const TURNS: [&str; 2] = ["turned", "tilted"];

fn turn(gpu: &mut GpuFixture, id: WindowId, how: &str) {
    let fx = gpu.fixture().state_mut().fx_mut();
    match how {
        "turned" => fx.set_rotation(id, 0.3),
        _ => {
            fx.set_rotation(id, 0.0);
            fx.set_tilt(id, Tilt::default().rotated(0.4, 0.2));
        }
    }
}

/// A half transparent white frame filled around its opaque white client alone, over the black
/// clear: past its smoothed outer edge every pixel of the turned window is the frame's gray or
/// lighter, up to the client's white; and off the client's edge the frame is one gray, where its
/// pieces meet too.
#[test]
fn a_turned_windows_frame_leaves_no_line_around_its_client_on_the_gpu() {
    let white = 0xFFFF_FF80;
    for (what, fill) in [
        ("gradient", gradient(white, white)),
        ("solid", Fill::Solid(Color(white))),
    ] {
        let name = format!("a_turned_windows_frame_leaves_no_line_around_its_client_{what}");
        let mut gpu = GpuFixture::new(&name);
        let mut client = gpu.fixture().connect().expect("a client");
        let look = Style {
            fill: Some(fill),
            backdrop: Some(Backdrop {
                blur_radius: 0.0,
                saturation: None,
                tint: Color(0),
                under_client: Some(false),
            }),
            ..Style::default()
        };
        let (_, _, width, height) = WINDOW;
        let (toplevel, id) = framed_window(&mut gpu, &mut client, (width, height), look);
        let state = gpu.fixture().state_mut();
        let size = state.windows().rect(id).expect("a frame").size();
        let frame = rect(45.0, 20.0, size.w(), size.h());
        state.apply_effect(Effect::Wm(WmOp::Place(id, frame)));
        let (left, top) = (frame.left() + 3.0, frame.top() + 28.0);
        let inside = rect(left, top, f64::from(width), f64::from(height));
        for how in TURNS {
            turn(&mut gpu, id, how);
            gpu.present();
            let image = gpu.read_output();
            let map = (gpu.fixture().state().window_projection(id)).expect("a turn");
            let back = map.inverse().expect("a turn back");
            let bar = Point::new(frame.left() + size.w() / 2.0, frame.top() + 14.0);
            let bar = map.map(bar).expect("on the output");
            let [gray, ..] = rgb(&image, bar.x() as u32, bar.y() as u32);
            assert!(gray.abs_diff(0x80) <= 2, "{what}, {how}: the frame: {gray}");
            let (mut looked, mut wrong) = (0, Vec::new());
            for (x, y) in (0..120).flat_map(|y| (0..160).map(move |x| (x, y))) {
                let at = Point::new(f64::from(x) + 0.5, f64::from(y) + 0.5);
                let at = back.map(at).expect("on the window's plane");
                if !frame.grown(-2.0).expect("a frame").contains_point(at) {
                    continue;
                }
                looked += 1;
                let [light, ..] = rgb(&image, x, y);
                let beside = !inside.grown(2.0).expect("a client").contains_point(at);
                if light.saturating_add(2) < gray || beside && light > gray + 2 {
                    wrong.push(((x, y), light));
                }
            }
            assert!(looked > 4000, "{what}, {how}: {looked} pixels");
            assert!(
                wrong.is_empty(),
                "{what}, {how}: {} pixels are not the frame's {gray}: {:?}",
                wrong.len(),
                &wrong[..wrong.len().min(5)]
            );
        }
        finish(gpu, client, toplevel);
    }
}

/// A turned or tilted window keeps the blur of its glass, of one around the client alone too:
/// under its bar, and under its translucent client where the glass goes under it, the edge of
/// what lies behind is blurred, and sharp above the window and where the glass leaves the client
/// out. A correction of the output's colors (ADR-048) is on it once, as on the rest.
#[test]
fn a_turned_windows_glass_blurs_what_lies_behind_it_on_the_gpu() {
    let mut gpu = GpuFixture::new("a_turned_windows_glass_blurs_what_lies_behind_it_on_the_gpu");
    let (client, id, _) = desk::glass_scene(&mut gpu, false);
    desk::at_rest(&mut gpu);
    for under_client in [true, false] {
        let size = (desk::CLIENT.0 as u32, desk::CLIENT.1 as u32);
        let glass = glass_decoration(size, 6.0, Some(under_client), None);
        (gpu.fixture().state_mut().ui_paint).published(id, Some(UiShows::Decoration(glass)));
        for how in TURNS {
            turn(&mut gpu, id, how);
            gpu.present();
            let image = gpu.read_output();
            let contrast = |y| desk::edge_contrast(&image, y);
            let what = format!("{how}, under the client: {under_client}");
            let (bar, client) = (contrast(desk::BAR_ROW), contrast(desk::CLIENT_ROW));
            assert!(bar < desk::BLURRED, "{what}: the bar blurs: {bar:#x}");
            let as_asked = match under_client {
                true => client < desk::BLURRED,
                false => client > desk::SHARP,
            };
            assert!(as_asked, "{what}: the client's part: {client:#x}");
            assert!(contrast(desk::OUTSIDE_ROW) > desk::SHARP, "{what}: sharp");
            let scene = gpu.prepared_scene_at(MonotonicClock.now());
            gpu.assert_corrected_once(&scene, &what);
        }
    }
    desk::finish(gpu, client);
}

/// A user's shader that draws the turned window's plane leaves the blur of its decoration's
/// glass where it is.
#[test]
fn a_planes_shader_keeps_the_blur_of_the_live_windows_glass_on_the_gpu() {
    let mut gpu =
        GpuFixture::new("a_planes_shader_keeps_the_blur_of_the_live_windows_glass_on_the_gpu");
    install(&mut gpu);
    let white = ShmContents::White {
        width: desk::CLIENT.0,
        height: desk::CLIENT.1,
    };
    let (client, id, _) = desk::glass_scene_of(&mut gpu, Scale120::ONE, white, false);
    desk::at_rest(&mut gpu);
    for how in TURNS {
        turn(&mut gpu, id, how);
        let now = koke_time::Clock::now(&crate::app::clock::MonotonicClock);
        let scene = gpu.prepared_scene_with(now, |scene| {
            for visual in scene.windows.iter_mut().filter_map(|w| w.visual.as_mut()) {
                visual.shader = Some(thinning(0.5));
            }
        });
        gpu.present_scene(&scene);
        let image = gpu.read_output();
        let bar = desk::edge_contrast(&image, desk::BAR_ROW);
        assert!(bar < desk::BLURRED, "{how}: the bar blurs: {bar:#x}");
        assert!(desk::edge_contrast(&image, desk::OUTSIDE_ROW) > desk::SHARP);
        let [red, ..] = image.rgba(desk::EDGE + 20, desk::CLIENT_ROW);
        assert!(
            (0x78..0xE0).contains(&red),
            "{how}: the shader thins the white client over the blue: {red:#x}"
        );
    }
    desk::finish(gpu, client);
}
