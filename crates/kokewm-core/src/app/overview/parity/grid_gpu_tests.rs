// SPDX-License-Identifier: GPL-3.0-or-later
//! O4 stage 2 (GRID), L3: today's expo and switcher pixel probes (`app::overview::gpu_tests`'
//! `the_expo_lays_out_the_groups_on_the_gpu` and
//! `the_switcher_shows_the_chosen_window_in_the_middle_on_the_gpu`) run on the default
//! package's expo and switcher (`overview-default`), declared at the fourth stage as a host
//! declares them (a test session, not the product path), within today's tolerances (feature
//! `gpu-tests`; run through `scripts/check-gpu.sh`). The heavy effects' trial markers are
//! bypassed, as today's probes do.

use std::time::Duration;

use koke_geom::{GlobalLogical, Point, Rect, Scale120, Size};
use koke_policy::contract::{
    Command, GridCell, GroupDecl, GroupId as PolicyGroupId, PolicyOutputId,
};
use koke_render::reference::Image8;
use koke_time::{Clock as _, MonoTime};

use crate::app::clock::MonotonicClock;
use crate::app::overview::Mode;
use crate::app::overview::expo::{Layout, OFFSET, ZOOM};
use crate::app::overview::modes::sample;
use crate::app::overview::switcher::SPEED;
use crate::app::policy::bridge::{Effect, policy_window};
use crate::testkit::client::{ShmContents, TestClient};
use crate::testkit::gpu_fixture::GpuFixture;
use crate::testkit::input_codes::{KEY_E, KEY_ESC, KEY_LEFTALT, KEY_LEFTMETA, KEY_TAB};
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The output of the probes (scale 1), today's.
const W: i32 = 640;
const H: i32 = 400;

/// Wayfire's `#1A1A1AFF`.
const BACKGROUND: u8 = 26;
/// White at Wayfire's `inactive_brightness` (0.7), as the scene blends it.
const DIMMED_WHITE: u8 = 179;

fn after(t: MonoTime, d: Duration) -> MonoTime {
    t.checked_add(d).expect("a time")
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect")
}

/// Maps `n` white `w`x`h` windows of `client`; their ids in the order mapped.
fn map_white(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
    n: usize,
    (w, h): (i32, i32),
) -> Vec<WindowId> {
    let mut ids = Vec::new();
    for _ in 0..n {
        let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
        client.commit(toplevel).expect("the initial commit");
        gpu.fixture().roundtrip(client).expect("a roundtrip");
        client
            .ack_configure_and_attach_shm(
                toplevel,
                ShmContents::White {
                    width: w,
                    height: h,
                },
            )
            .expect("mapped");
        gpu.fixture().roundtrip(client).expect("a roundtrip");
        ids.push(
            gpu.fixture()
                .state()
                .windows()
                .focus()
                .expect("the new window"),
        );
    }
    ids
}

/// The default package's four modes declared at the fourth stage, as a host declares them.
fn declare_defaults(gpu: &mut GpuFixture) {
    let mut batch = vec![Command::ResetDeclarations];
    batch.extend(
        (sample::default_modes().into_iter()).map(|m| Command::DeclareOverview(Box::new(m))),
    );
    gpu.fixture().state_mut().apply_commands(batch, 4);
}

/// Wayfire's 4x3 grid of groups 1–12 on the fixture's output, `windows` each given its
/// group, the output showing group 1.
fn group(gpu: &mut GpuFixture, windows: &[(WindowId, u32)]) {
    let fixture = gpu.fixture();
    let output = PolicyOutputId(fixture.output_id().0);
    let mut commands = vec![Command::DeclareGroups(
        (0..12)
            .map(|i| GroupDecl {
                id: PolicyGroupId(i + 1),
                name: format!("{}", i + 1),
                output: None,
                cell: Some(GridCell {
                    column: i % 4,
                    row: i / 4,
                }),
            })
            .collect(),
    )];
    commands.extend(windows.iter().map(|&(id, group)| Command::SetGroup {
        id: policy_window(id),
        group: Some(PolicyGroupId(group)),
    }));
    commands.push(Command::ActivateGroup {
        output,
        group: PolicyGroupId(1),
        transition: None,
    });
    fixture.state_mut().apply_commands(commands, 2);
}

/// The red channel of `image` at (`x`, `y`), rounded to pixels.
fn red(image: &Image8, (x, y): (f64, f64)) -> u8 {
    image.rgba(x as u32, y as u32)[0]
}

/// Today's expo probe on the default package's expo: three white 320x200 windows at the
/// origin, of groups 1, 2 and 6, on a 640x400 output showing group 1; Mod+E opens the declared
/// expo (not today's), and once it opened (300 ms) the output is `#1A1A1AFF` but for the
/// windows drawn small in their groups' tiles (`offset` 10 apart): group 1's chosen, white;
/// the others at 0.7. The gaps and the empty tiles show the background. Escape closes it
/// after its zoom, and its thumbnails are let go.
#[test]
fn the_default_expo_lays_out_the_groups_as_today_s_on_the_gpu() {
    let mut gpu = GpuFixture::new("the_default_expo_lays_out_the_groups_as_today_s_on_the_gpu");
    gpu.fixture().bypass_trial_markers();
    gpu.set_output(W, H, Scale120::ONE);
    let mut client = gpu.fixture().connect().expect("a client");
    let ids = map_white(&mut gpu, &mut client, 3, (320, 200));
    for &id in &ids {
        gpu.fixture()
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::Place(id, rect(0.0, 0.0, 320.0, 200.0))));
    }
    group(&mut gpu, &[(ids[0], 1), (ids[1], 2), (ids[2], 6)]);
    declare_defaults(&mut gpu);
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(gpu.present(), "the desktop");
    gpu.read_output();

    let start = MonotonicClock.now();
    gpu.fixture().key_combo(&[KEY_LEFTMETA, KEY_E]);
    let output = gpu.fixture().output_id();
    assert_eq!(
        gpu.fixture().state().overview_shown(),
        Some((Mode::Declared(1), output)),
        "the default package's expo, not today's"
    );
    assert!(gpu.present_at(after(start, ZOOM + Duration::from_millis(5))));
    assert_eq!(gpu.thumbnails_kept(), 3);
    let image = gpu.read_output();

    let layout =
        Layout::new(rect(0.0, 0.0, f64::from(W), f64::from(H)), 4, 3, OFFSET).expect("a layout");
    let inside = |cell| {
        let tile = layout.tile(cell);
        (
            tile.left() + tile.width() / 4.0,
            tile.top() + tile.height() / 4.0,
        )
    };
    let gap = {
        let a = layout.tile((0, 0));
        (a.right() + OFFSET / 2.0, a.top() + a.height() / 2.0)
    };
    let empty = {
        let t = layout.tile((3, 2));
        (t.left() + t.width() / 2.0, t.top() + t.height() / 2.0)
    };
    let found = [
        ("group 1, chosen", red(&image, inside((0, 0))), 255),
        ("group 2", red(&image, inside((1, 0))), DIMMED_WHITE),
        ("group 6", red(&image, inside((1, 1))), DIMMED_WHITE),
        ("a gap", red(&image, gap), BACKGROUND),
        ("an empty tile", red(&image, empty), BACKGROUND),
        ("a corner", red(&image, (1.0, 1.0)), BACKGROUND),
    ];
    for (what, got, want) in found {
        assert!(got.abs_diff(want) <= 1, "{what}: {got}, not {want}");
    }

    gpu.fixture().key_combo(&[KEY_ESC]);
    let closed = MonotonicClock.now();
    assert!(gpu.present_at(after(closed, ZOOM + Duration::from_millis(5))));
    assert!(gpu.present_at(after(closed, ZOOM + Duration::from_millis(10))));
    assert_eq!(gpu.fixture().state().overview_shown(), None, "closed");
    assert_eq!(gpu.thumbnails_kept(), 0, "let go once the expo closed");
    let desktop = gpu.read_output();
    assert_eq!(
        red(&desktop, (160.0, 100.0)),
        255,
        "group 1's window as it is"
    );

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// Today's switcher probe on the default package's switcher: Alt+Tab over two white windows
/// on a black desktop opens the declared switcher (not today's); once it faded in (500 ms),
/// the window chosen is white in the middle of the output and the desktop behind it dimmed
/// (black stays black). Letting Alt go closes it at once, its thumbnails let go.
#[test]
fn the_default_switcher_shows_the_chosen_window_in_the_middle_on_the_gpu() {
    let mut gpu =
        GpuFixture::new("the_default_switcher_shows_the_chosen_window_in_the_middle_on_the_gpu");
    gpu.fixture().bypass_trial_markers();
    gpu.set_output(W, H, Scale120::ONE);
    let mut client = gpu.fixture().connect().expect("a client");
    let ids = map_white(&mut gpu, &mut client, 2, (160, 100));
    gpu.fixture()
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(
            ids[0],
            rect(0.0, 0.0, 160.0, 100.0),
        )));
    gpu.fixture()
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(
            ids[1],
            rect(480.0, 300.0, 160.0, 100.0),
        )));
    declare_defaults(&mut gpu);
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(gpu.present());
    gpu.read_output();

    let start = MonotonicClock.now();
    gpu.fixture().key(KEY_LEFTALT, true);
    gpu.fixture().key_combo(&[KEY_TAB]);
    let output = gpu.fixture().output_id();
    assert_eq!(
        gpu.fixture().state().overview_shown(),
        Some((Mode::Declared(3), output)),
        "the default package's switcher, not today's"
    );
    assert!(gpu.present_at(after(start, SPEED + Duration::from_millis(5))));
    let image = gpu.read_output();
    assert_eq!(
        red(&image, (320.0, 200.0)),
        255,
        "the chosen window in the middle"
    );
    assert_eq!(red(&image, (320.0, 20.0)), 0, "the desktop's black, dimmed");
    let dimmed_white = red(&image, (20.0, 20.0));
    assert!(
        dimmed_white < 200,
        "the window behind, dimmed by the backdrop: {dimmed_white}"
    );

    gpu.fixture().key(KEY_LEFTALT, false);
    assert!(gpu.present());
    assert_eq!(
        gpu.fixture().state().overview_shown(),
        None,
        "closed at once"
    );
    assert_eq!(gpu.thumbnails_kept(), 0);
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}
