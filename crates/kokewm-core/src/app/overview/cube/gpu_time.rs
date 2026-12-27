// SPDX-License-Identifier: GPL-3.0-or-later
//! The GPU time of the cube's scene at 4K (ADR-027 decision 12: 3.0 ms; feature `gpu-tests`,
//! run through `scripts/check-gpu.sh`), without validation. The user's desktop may share the
//! GPU: printed for the record; a tenfold overrun fails.

use std::time::Duration;

use koke_geom::{Point, Rect, Scale120, Size};
use koke_policy::contract::{
    Command, GridCell, GroupDecl, GroupId as PolicyGroupId, PolicyOutputId,
};
use koke_time::Clock as _;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::Anchor;

use crate::app::clock::MonotonicClock;
use crate::app::overview::Mode;
use crate::app::overview::sky::gpu_tests::{until_in, write_image};
use crate::app::policy::bridge::{Effect, policy_window};
use crate::config::{Config, Deform, SkydomeConfig};
use crate::input::InputEvent;
use crate::testkit::client::{LayerSpec, ShmContents, TestClient};
use crate::testkit::gpu_fixture::GpuFixture;
use crate::testkit::input_codes::{BTN_LEFT, KEY_LEFTALT, KEY_LEFTCTRL};
use crate::wm::ops::WmOp;

const BUDGET: Duration = Duration::from_millis(3);
/// The frames measured at each angle.
const FRAMES: u64 = 24;

/// A wallpaper over the whole output, and twelve 1200x800 windows, three on each of the four
/// workspaces of the grid's row.
fn desk(gpu: &mut GpuFixture, client: &mut TestClient) {
    let wallpaper = client
        .create_layer_surface(&LayerSpec {
            size: (0, 0),
            anchor: Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right,
            exclusive_zone: -1,
            ..LayerSpec::top_panel(Layer::Background, 0)
        })
        .expect("a wallpaper");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    client.ack_layer_and_attach(wallpaper).expect("its buffer");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    let output = PolicyOutputId(gpu.fixture().output_id().0);
    let mut commands = vec![Command::DeclareGroups(
        (1..=4)
            .map(|n| GroupDecl {
                id: PolicyGroupId(n),
                name: format!("{n}"),
                output: None,
                cell: Some(GridCell {
                    column: n - 1,
                    row: 0,
                }),
            })
            .collect(),
    )];
    for i in 0..12u32 {
        let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
        client.commit(toplevel).expect("the initial commit");
        gpu.fixture().roundtrip(client).expect("a roundtrip");
        client
            .ack_configure_and_attach_shm(
                toplevel,
                ShmContents::White {
                    width: 1200,
                    height: 800,
                },
            )
            .expect("mapped");
        gpu.fixture().roundtrip(client).expect("a roundtrip");
        let state = gpu.fixture().state_mut();
        let id = state.windows().focus().expect("the new window");
        let at = Point::new(
            120.0 + f64::from(i % 3) * 540.0,
            90.0 + f64::from(i % 3) * 230.0,
        );
        let place = Rect::new(at, Size::new(1200.0, 800.0).expect("a size")).expect("a frame");
        state.apply_effect(Effect::Wm(WmOp::Place(id, place)));
        commands.push(Command::SetGroup {
            id: policy_window(id),
            group: Some(PolicyGroupId(i / 3 + 1)),
        });
    }
    commands.push(Command::ActivateGroup {
        output,
        group: PolicyGroupId(1),
        transition: None,
    });
    gpu.fixture().state_mut().apply_commands(commands, 2);
    gpu.fixture().roundtrip(client).expect("a roundtrip");
}

/// The median scene time of the open cube turned `degrees`, its sky wholly in if it has one,
/// and how many faces it draws.
fn turned(gpu: &mut GpuFixture, degrees: f64) -> (Duration, usize) {
    let fixture = gpu.fixture();
    let output = fixture.output_id();
    let mut time_us = 2_000_000_000;
    let mut move_to = |fixture: &mut crate::testkit::fixture::Fixture, x: f64| {
        time_us += 1000;
        fixture.inject(InputEvent::PointerMotionAbsolute {
            output,
            at: Point::new(x, 700.0),
            time_us,
        });
    };
    move_to(fixture, 1200.0);
    fixture.key(KEY_LEFTALT, true);
    fixture.key(KEY_LEFTCTRL, true);
    fixture.button(BTN_LEFT, true);
    let speed = fixture.state().config().effects.cube.speed_spin_horiz;
    move_to(fixture, 1200.0 + degrees.to_radians() / speed);
    fixture.inject(InputEvent::PointerLeft);
    assert_eq!(fixture.state().overview_shown(), Some((Mode::Cube, output)));
    let sky = fixture.state().config().effects.skydome.is_some();
    let mut opened = MonotonicClock
        .now()
        .checked_add(Duration::from_millis(400))
        .expect("a time");
    if sky {
        opened = until_in(gpu, opened);
    }
    let mut faces = 0;
    let mut times: Vec<Duration> = (0..FRAMES)
        .map(|i| {
            let target = opened
                .checked_add(Duration::from_millis(7 * i))
                .expect("a time");
            let scene = gpu.prepared_scene_at(target);
            faces = scene.cube.as_ref().expect("the cube").faces.len();
            gpu.present_measured(&scene).scene
        })
        .collect();
    times.sort();
    gpu.fixture()
        .state_mut()
        .end_overview(crate::app::overview::End::VtLeft);
    gpu.fixture().button(BTN_LEFT, false);
    gpu.fixture()
        .inject(InputEvent::KeyboardReset { held: Vec::new() });
    (times[times.len() / 2], faces)
}

#[test]
fn the_cube_time_without_validation_against_its_budget() {
    let mut gpu = GpuFixture::for_timing("the_cube_time_without_validation_against_its_budget");
    gpu.fixture().bypass_trial_markers();
    gpu.set_output(3840, 2160, Scale120::from_wire(180).expect("a scale"));
    let mut client = gpu.fixture().connect().expect("a client");
    desk(&mut gpu, &mut client);
    let dir = tempfile::tempdir().expect("a directory");
    let texture = dir.path().join("sky.png");
    write_image(&texture, (4096, 2048), 90);
    let skydome = SkydomeConfig {
        texture,
        mirror: true,
    };
    for (looks, skydome, deform) in [
        ("plain", None, Deform::None),
        ("sky", Some(skydome), Deform::None),
        ("cylinder", None, Deform::Cylinder),
        ("star", None, Deform::Star),
    ] {
        let mut config = Config::default();
        config.effects.skydome = skydome;
        config.effects.cube.deform = deform;
        gpu.fixture().state_mut().use_config(config);
        for degrees in [0.0, 30.0, 45.0] {
            let (scene, faces) = turned(&mut gpu, degrees);
            eprintln!(
                "cube at 4K, {looks}, {degrees} degrees, {faces} faces: scene {scene:?} \
                 (budget {BUDGET:?})"
            );
            assert!(scene < BUDGET * 10, "{scene:?}");
        }
    }
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}
