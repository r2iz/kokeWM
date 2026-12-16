// SPDX-License-Identifier: GPL-3.0-or-later
//! L3: the expo and the switcher on the GPU (feature `gpu-tests`; run through
//! `scripts/check-gpu.sh`), read back by an independent device: expo's layout (its tiles
//! `offset` apart on Wayfire's `#1A1A1AFF`, the selected one at full brightness, the others
//! at 0.7), its windows drawn from their thumbnails' mips (only while it shows; let go once
//! it closed), the switcher's row; and the GPU time of an expo of 12 groups and 20 windows
//! at 4K against its budget (m4-plan 6.3), validated and, for the record, without validation
//! (J-1163). The heavy effects' trial markers are bypassed, as `--debug-no-trial-markers`
//! does. On the product path (O4's stage 3: the default package's declared expo and switcher,
//! `product_tests::product`); the tiles' layout and the numbers are today's Rust expo's, the
//! parity tool's reference.

use std::time::Duration;

use koke_geom::{GlobalLogical, Point, Rect, Scale120, Size};
use koke_policy::contract::{
    Command, GridCell, GroupDecl, GroupId as PolicyGroupId, PolicyOutputId,
};
use koke_render::reference::Image8;
use koke_time::{Clock as _, MonoTime};

use super::expo::{Layout, OFFSET, ZOOM};
use super::product_tests::{EXPO, SWITCHER, product, thumbnails};
use super::switcher::SPEED;
use crate::app::clock::MonotonicClock;
use crate::app::policy::bridge::{Effect, policy_window};
use crate::app::thumbnails::NEW_THUMBNAILS_PER_FRAME;
use crate::testkit::client::{ShmContents, TestClient};
use crate::testkit::gpu_fixture::GpuFixture;
use crate::testkit::input_codes::{KEY_E, KEY_ESC, KEY_LEFTALT, KEY_LEFTMETA, KEY_TAB};
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The output of the layout tests (scale 1).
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

/// Whether `output` asks for another frame for the mode it shows: its motion, or the
/// declared mode's thumbnails still to draw (`State::output_animating`'s parts of the modes).
fn needs_frame(gpu: &mut GpuFixture, output: crate::input::OutputId) -> bool {
    let state = gpu.fixture().state();
    state.overview_needs_frame(output) || state.declared_draw_needs_frame(output)
}

/// The red channel of `image` at (`x`, `y`), rounded to pixels.
fn red(image: &Image8, (x, y): (f64, f64)) -> u8 {
    image.rgba(x as u32, y as u32)[0]
}

/// m4-plan E9's L3 (6.2: the expo's layout, gap 10, brightness 0.7): three white 320x200
/// windows at the origin, of groups 1, 2 and 6, on a 640x400 output showing group 1. Once
/// the expo opened (300 ms), the output is `#1A1A1AFF` but for the windows drawn small in
/// their groups' tiles (`offset` 10 apart): group 1's selected, white; the others at 0.7.
/// The gaps between the tiles and the empty tiles show the background. The windows come
/// from their thumbnails, kept while the expo shows and let go once it closed.
#[test]
fn the_expo_lays_out_the_groups_on_the_gpu() {
    let mut gpu = GpuFixture::new("the_expo_lays_out_the_groups_on_the_gpu");
    gpu.fixture().bypass_trial_markers();
    product(gpu.fixture());
    gpu.set_output(W, H, Scale120::ONE);
    let mut client = gpu.fixture().connect().expect("a client");
    let ids = map_white(&mut gpu, &mut client, 3, (320, 200));
    for &id in &ids {
        gpu.fixture()
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::Place(id, rect(0.0, 0.0, 320.0, 200.0))));
    }
    group(&mut gpu, &[(ids[0], 1), (ids[1], 2), (ids[2], 6)]);
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(gpu.present(), "the desktop");
    gpu.read_output();

    let start = MonotonicClock.now();
    gpu.fixture().key_combo(&[KEY_LEFTMETA, KEY_E]);
    let output = gpu.fixture().output_id();
    assert_eq!(gpu.fixture().state().overview_shown(), Some((EXPO, output)));
    // The frame's submission draws the thumbnails before the scene that samples them.
    assert!(gpu.present_at(after(start, ZOOM + Duration::from_millis(5))));
    assert_eq!(gpu.thumbnails_kept(), 3);
    let image = gpu.read_output();

    let layout =
        Layout::new(rect(0.0, 0.0, f64::from(W), f64::from(H)), 4, 3, OFFSET).expect("a layout");
    let inside = |cell| {
        let tile = layout.tile(cell);
        // The middle of the window's miniature: its quarter of the tile's top left.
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
        ("group 1, selected", red(&image, inside((0, 0))), 255),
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

/// m4-plan E13's L3: Alt+Tab over two white windows on a black desktop: once the switcher
/// faded in (500 ms), the window chosen is white in the middle of the output and the desktop
/// behind it dimmed (black stays black).
#[test]
fn the_switcher_shows_the_chosen_window_in_the_middle_on_the_gpu() {
    let mut gpu = GpuFixture::new("the_switcher_shows_the_chosen_window_in_the_middle_on_the_gpu");
    gpu.fixture().bypass_trial_markers();
    product(gpu.fixture());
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
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(gpu.present());
    gpu.read_output();

    let start = MonotonicClock.now();
    gpu.fixture().key(KEY_LEFTALT, true);
    gpu.fixture().key_combo(&[KEY_TAB]);
    let output = gpu.fixture().output_id();
    assert_eq!(
        gpu.fixture().state().overview_shown(),
        Some((SWITCHER, output))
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
    assert_eq!(gpu.thumbnails_kept(), 0);
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// J-1163's cut of the expo's first frames: an opening draws at most
/// [`NEW_THUMBNAILS_PER_FRAME`] thumbnails a frame (each with its window's raw layer and
/// mips), those of the windows the frame shows first, the others at the next frames, which
/// the output asks for while some are still to draw. 24 white 64x48 windows, two in each of
/// Wayfire's 12 groups, the output showing group 12 (the last tile, whose windows come last
/// in the expo's order): the first frame, at the start of the zoom out of group 12's tile,
/// shows its two windows from their thumbnails.
#[test]
fn the_expo_draws_a_few_thumbnails_a_frame_those_it_shows_first_on_the_gpu() {
    let mut gpu =
        GpuFixture::new("the_expo_draws_a_few_thumbnails_a_frame_those_it_shows_first_on_the_gpu");
    gpu.fixture().bypass_trial_markers();
    product(gpu.fixture());
    gpu.set_output(W, H, Scale120::ONE);
    let mut client = gpu.fixture().connect().expect("a client");
    let ids = map_white(&mut gpu, &mut client, 24, (64, 48));
    for (i, &id) in ids.iter().enumerate() {
        let at = if i % 12 == 11 {
            // Group 12's two windows.
            (100.0 + 300.0 * (i / 12) as f64, 100.0)
        } else {
            (0.0, 300.0)
        };
        gpu.fixture()
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::Place(id, rect(at.0, at.1, 64.0, 48.0))));
    }
    let groups: Vec<(WindowId, u32)> = ids
        .iter()
        .enumerate()
        .map(|(i, &id)| (id, (i % 12) as u32 + 1))
        .collect();
    group(&mut gpu, &groups);
    let output = gpu.fixture().output_id();
    gpu.fixture().state_mut().apply_commands(
        vec![Command::ActivateGroup {
            output: PolicyOutputId(output.0),
            group: PolicyGroupId(12),
            transition: None,
        }],
        2,
    );
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(gpu.present());
    gpu.read_output();

    let start = MonotonicClock.now();
    gpu.fixture().key_combo(&[KEY_LEFTMETA, KEY_E]);
    let first = gpu.present_prepared_at(after(start, Duration::from_millis(1)));
    assert_eq!(gpu.thumbnails_kept(), NEW_THUMBNAILS_PER_FRAME);
    assert_eq!(gpu.window_layers(), NEW_THUMBNAILS_PER_FRAME);
    let with: Vec<WindowId> = thumbnails(gpu.fixture().state(), &first, output)
        .into_iter()
        .filter(|t| t.thumbnail.is_some())
        .map(|t| t.window)
        .collect();
    assert_eq!(with.len(), NEW_THUMBNAILS_PER_FRAME);
    for id in [ids[11], ids[23]] {
        assert!(with.contains(&id), "group 12's windows show first");
    }
    let image = gpu.read_output();
    let white = (0..400)
        .step_by(4)
        .flat_map(|y| {
            (0..640)
                .step_by(4)
                .map(move |x| (f64::from(x), f64::from(y)))
        })
        .filter(|&p| red(&image, p) == 255)
        .count();
    assert!(white > 0, "they show from their thumbnails");
    // Past the zoom, the output asks for frames until every thumbnail is drawn.
    let mut target = after(start, ZOOM + Duration::from_millis(5));
    let mut kept = vec![gpu.thumbnails_kept()];
    while needs_frame(&mut gpu, output) && kept.len() < 8 {
        assert!(gpu.present_at(target));
        kept.push(gpu.thumbnails_kept());
        target = after(target, Duration::from_millis(7));
    }
    let n = NEW_THUMBNAILS_PER_FRAME;
    assert_eq!(kept[..4], [n, 2 * n, 3 * n, 24], "{kept:?}");
    assert!(
        !needs_frame(&mut gpu, output),
        "no frame once every thumbnail is drawn: {kept:?}"
    );

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// CP-M4-4 R3-4: the expo keeps each window's thumbnail by its layer's revision. A window of
/// no group shows in every tile from one thumbnail. Frames with nothing changed copy no
/// layer and fill no mips; a window's new contents are copied once, its mips filled, and its
/// miniatures show them.
#[test]
fn the_expo_copies_a_thumbnail_again_only_when_its_window_changed_on_the_gpu() {
    let mut gpu = GpuFixture::new(
        "the_expo_copies_a_thumbnail_again_only_when_its_window_changed_on_the_gpu",
    );
    gpu.fixture().bypass_trial_markers();
    product(gpu.fixture());
    gpu.set_output(W, H, Scale120::ONE);
    let mut client = gpu.fixture().connect().expect("a client");
    let mut toplevels = Vec::new();
    for at in [(0.0, 0.0), (400.0, 300.0)] {
        let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
        client.commit(toplevel).expect("the initial commit");
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        client
            .ack_configure_and_attach_shm(
                toplevel,
                ShmContents::White {
                    width: 64,
                    height: 48,
                },
            )
            .expect("mapped");
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        let id = gpu.fixture().state().windows().focus().expect("the window");
        gpu.fixture()
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::Place(id, rect(at.0, at.1, 64.0, 48.0))));
        toplevels.push((toplevel, id));
    }
    let (groupless, grouped) = (toplevels[0], toplevels[1]);
    group(&mut gpu, &[(grouped.1, 1)]);
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(gpu.present());
    gpu.read_output();

    let start = MonotonicClock.now();
    gpu.fixture().key_combo(&[KEY_LEFTMETA, KEY_E]);
    let output = gpu.fixture().output_id();
    let mut target = after(start, ZOOM + Duration::from_millis(5));
    let mut frames = 0;
    loop {
        if gpu.present_at(target) {
            gpu.read_output();
        }
        frames += 1;
        if !needs_frame(&mut gpu, output) || frames > 8 {
            break;
        }
        target = after(target, Duration::from_millis(7));
    }
    assert_eq!(
        gpu.thumbnails_kept(),
        2,
        "one thumbnail each, the groupless window's in every tile"
    );
    let layout =
        Layout::new(rect(0.0, 0.0, f64::from(W), f64::from(H)), 4, 3, OFFSET).expect("a layout");
    let groupless_at = |cell| {
        let tile = layout.tile(cell);
        (tile.left() + 3.0, tile.top() + 3.0)
    };
    let before = gpu.read_output();
    assert_eq!(
        red(&before, groupless_at((0, 0))),
        255,
        "in the tile selected"
    );
    let dimmed = red(&before, groupless_at((2, 1)));
    assert!(
        dimmed.abs_diff(DIMMED_WHITE) <= 1,
        "in another tile: {dimmed}"
    );

    let still = gpu.present_measured_passes_at(after(target, Duration::from_millis(7)));
    assert_eq!(
        (still.layer, still.mip_gen),
        (None, None),
        "nothing changed: the thumbnails as they were"
    );

    client
        .rewrite(groupless.0, [0, 0, 64, 48])
        .expect("new contents: transparent");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let changed = gpu.present_measured_passes_at(after(target, Duration::from_millis(14)));
    assert!(changed.layer.is_some(), "its layer copied again");
    assert!(changed.mip_gen.is_some(), "its mips filled again");
    assert_eq!(gpu.thumbnails_kept(), 2);
    let after_change = gpu.read_output();
    for cell in [(0, 0), (2, 1)] {
        let now = red(&after_change, groupless_at(cell));
        assert!(
            now.abs_diff(BACKGROUND) <= 1,
            "{cell:?}: the new contents show: {now}"
        );
    }
    let again = gpu.present_measured_passes_at(after(target, Duration::from_millis(21)));
    assert_eq!((again.layer, again.mip_gen), (None, None), "copied once");

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// J-1163's cut starves no window: the thumbnails that waited at a frame are drawn first at
/// the next. Two windows more than a frame draws, all of group 1 (shown) and all changing
/// at every frame: within two frames of the expo's opening, every one showed from its
/// thumbnail.
#[test]
fn the_expo_draws_the_thumbnails_that_waited_first_on_the_gpu() {
    let mut gpu = GpuFixture::new("the_expo_draws_the_thumbnails_that_waited_first_on_the_gpu");
    gpu.fixture().bypass_trial_markers();
    product(gpu.fixture());
    gpu.set_output(W, H, Scale120::ONE);
    let mut client = gpu.fixture().connect().expect("a client");
    let n = NEW_THUMBNAILS_PER_FRAME + 2;
    let mut toplevels = Vec::new();
    for i in 0..n {
        let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
        client.commit(toplevel).expect("the initial commit");
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        client
            .ack_configure_and_attach_shm(
                toplevel,
                ShmContents::White {
                    width: 64,
                    height: 48,
                },
            )
            .expect("mapped");
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        let id = gpu.fixture().state().windows().focus().expect("the window");
        let at = (20.0 + 72.0 * i as f64, 100.0);
        gpu.fixture()
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::Place(id, rect(at.0, at.1, 64.0, 48.0))));
        toplevels.push((toplevel, id));
    }
    let groups: Vec<(WindowId, u32)> = toplevels.iter().map(|&(_, id)| (id, 1)).collect();
    group(&mut gpu, &groups);
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(gpu.present());
    gpu.read_output();

    let start = MonotonicClock.now();
    gpu.fixture().key_combo(&[KEY_LEFTMETA, KEY_E]);
    let mut showed = std::collections::HashSet::new();
    for frame in 0..2u64 {
        for &(toplevel, _) in &toplevels {
            client.rewrite(toplevel, [0, 0, 64, 48]).expect("changed");
        }
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        let scene = gpu.present_prepared_at(after(start, Duration::from_millis(1 + 7 * frame)));
        let output = gpu.fixture().output_id();
        showed.extend(
            thumbnails(gpu.fixture().state(), &scene, output)
                .into_iter()
                .filter(|t| t.thumbnail.is_some())
                .map(|t| t.window),
        );
    }
    assert_eq!(showed.len(), n, "every window showed: {showed:?}");

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// CP-M4-R1 S2-1 (= S1-2): with 13 windows, all of group 1 (shown) and all changing at every
/// frame, the waiting ones take their turns first in, first out: over six frames of the
/// expo, each window's thumbnail is drawn anew (its revision changes) at least once in every
/// three frames in a row (ceil(13 / 6)), the 13th too.
#[test]
fn the_expo_draws_every_thumbnail_within_ceil_n_over_six_frames_on_the_gpu() {
    let mut gpu =
        GpuFixture::new("the_expo_draws_every_thumbnail_within_ceil_n_over_six_frames_on_the_gpu");
    gpu.fixture().bypass_trial_markers();
    product(gpu.fixture());
    gpu.set_output(W, H, Scale120::ONE);
    let mut client = gpu.fixture().connect().expect("a client");
    let n = 2 * NEW_THUMBNAILS_PER_FRAME + 1;
    let mut toplevels = Vec::new();
    for i in 0..n {
        let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
        client.commit(toplevel).expect("the initial commit");
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        client
            .ack_configure_and_attach_shm(
                toplevel,
                ShmContents::White {
                    width: 64,
                    height: 48,
                },
            )
            .expect("mapped");
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        let id = gpu.fixture().state().windows().focus().expect("the window");
        let at = (20.0 + 88.0 * (i % 7) as f64, 100.0 + 70.0 * (i / 7) as f64);
        gpu.fixture()
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::Place(id, rect(at.0, at.1, 64.0, 48.0))));
        toplevels.push((toplevel, id));
    }
    let groups: Vec<(WindowId, u32)> = toplevels.iter().map(|&(_, id)| (id, 1)).collect();
    group(&mut gpu, &groups);
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(gpu.present());
    gpu.read_output();

    let start = MonotonicClock.now();
    gpu.fixture().key_combo(&[KEY_LEFTMETA, KEY_E]);
    let frames = 6;
    // drawn[frame][window]: whether the frame drew the window's thumbnail anew.
    let mut drawn = vec![vec![false; n]; frames];
    let mut revisions: Vec<Option<u64>> = vec![None; n];
    for (frame, drawn) in drawn.iter_mut().enumerate() {
        for &(toplevel, _) in &toplevels {
            client.rewrite(toplevel, [0, 0, 64, 48]).expect("changed");
        }
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        let at = after(start, Duration::from_millis(1 + 7 * frame as u64));
        let scene = gpu.present_prepared_at(at);
        // The host lets go of the frame, as it would before the next one.
        gpu.release_host_buffers();
        let output = gpu.fixture().output_id();
        let shown = thumbnails(gpu.fixture().state(), &scene, output);
        assert_eq!(shown.len(), n);
        for (window, &(_, id)) in toplevels.iter().enumerate() {
            let miniature = shown
                .iter()
                .find(|t| t.window == id)
                .expect("its thumbnail");
            let revision = miniature.thumbnail.as_ref().map(|t| t.revision);
            drawn[window] = revision.is_some() && revision != revisions[window];
            revisions[window] = revision;
        }
    }
    let bound = n.div_ceil(NEW_THUMBNAILS_PER_FRAME);
    for first in 0..=frames - bound {
        for window in 0..n {
            assert!(
                (first..first + bound).any(|frame| drawn[frame][window]),
                "window {window} was not drawn in frames {first}..{}: {drawn:?}",
                first + bound
            );
        }
    }

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// CP-M5b-4 K1-2 (J-2926): a thumbnail carries the decodes of the layer it copied. One
/// window more than a frame draws, all PQ and shown: once every thumbnail is drawn, all
/// change and go untagged at once; the frame draws six again (untagged now), and the one
/// whose turn did not come shows the thumbnail it had, with its PQ decodes, while its window
/// is untagged already.
#[test]
fn a_thumbnail_that_waits_keeps_the_decodes_it_copied_on_the_gpu() {
    use koke_color::Tf;
    use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
        Primaries, TransferFunction,
    };

    use crate::app::color::planned_colors;
    use crate::testkit::client::ParamsRequest;

    let mut gpu = GpuFixture::new("a_thumbnail_that_waits_keeps_the_decodes_it_copied_on_the_gpu");
    gpu.fixture().bypass_trial_markers();
    product(gpu.fixture());
    gpu.set_output(W, H, Scale120::ONE);
    let mut client = gpu.fixture().connect().expect("a client");
    let manager = client.bind_color_manager(2).expect("a manager");
    let creator = client.create_params(manager).expect("a creator");
    for request in [
        ParamsRequest::TfNamed(TransferFunction::St2084Pq.into()),
        ParamsRequest::PrimariesNamed(Primaries::Bt2020.into()),
    ] {
        client.params(creator, request).expect("a request");
    }
    let pq = client.create_from_params(creator).expect("a create");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let n = NEW_THUMBNAILS_PER_FRAME + 1;
    let mut toplevels = Vec::new();
    for i in 0..n {
        let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
        client.commit(toplevel).expect("the initial commit");
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        client
            .ack_configure_and_attach_shm(
                toplevel,
                ShmContents::White {
                    width: 64,
                    height: 48,
                },
            )
            .expect("mapped");
        let color = client
            .get_color_surface(manager, toplevel)
            .expect("a color object");
        client.set_surface_description(color, pq, 0).expect("a set");
        client.commit(toplevel).expect("in PQ");
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        let id = gpu.fixture().state().windows().focus().expect("the window");
        let at = (20.0 + 72.0 * i as f64, 100.0);
        gpu.fixture()
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::Place(id, rect(at.0, at.1, 64.0, 48.0))));
        toplevels.push((toplevel, color));
    }
    let ids: Vec<(WindowId, u32)> = gpu
        .fixture()
        .state()
        .windows()
        .iter()
        .map(|(id, _)| (id, 1))
        .collect();
    group(&mut gpu, &ids);
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(gpu.present());

    let start = MonotonicClock.now();
    gpu.fixture().key_combo(&[KEY_LEFTMETA, KEY_E]);
    let mut revisions = Vec::new();
    for frame in 0..2u64 {
        let scene = gpu.present_prepared_at(after(start, Duration::from_millis(1 + 7 * frame)));
        gpu.release_host_buffers();
        let output = gpu.fixture().output_id();
        let shown = thumbnails(gpu.fixture().state(), &scene, output);
        revisions = (ids.iter())
            .map(|&(id, _)| {
                let miniature = shown
                    .iter()
                    .find(|t| t.window == id)
                    .expect("its thumbnail");
                miniature.thumbnail.as_ref().map(|t| t.revision)
            })
            .collect();
    }
    assert!(
        revisions.iter().all(Option::is_some),
        "all drawn: {revisions:?}"
    );

    for &(toplevel, color) in &toplevels {
        client.unset_surface_description(color).expect("an unset");
        client.rewrite(toplevel, [0, 0, 64, 48]).expect("changed");
    }
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let scene = gpu.present_prepared_at(after(start, Duration::from_millis(15)));
    gpu.release_host_buffers();
    let output = gpu.fixture().output_id();
    let shown = thumbnails(gpu.fixture().state(), &scene, output);
    let mut waited = Vec::new();
    for (at, &(id, _)) in ids.iter().enumerate() {
        let miniature = shown
            .iter()
            .find(|t| t.window == id)
            .expect("its thumbnail");
        let thumbnail = miniature.thumbnail.as_ref().expect("a thumbnail");
        let window = gpu
            .fixture()
            .state()
            .windows()
            .get(id)
            .expect("the window")
            .window()
            .clone();
        assert!(
            planned_colors().window(&window).is_plain(),
            "window {at} is untagged now"
        );
        let tfs: Vec<Tf> = thumbnail
            .decodes
            .iter()
            .filter(|d| !d.is_untagged())
            .map(|d| d.tf())
            .collect();
        if Some(thumbnail.revision) == revisions[at] {
            waited.push(at);
            assert_eq!(
                tfs,
                [Tf::St2084Pq],
                "window {at} waits with its image's decodes"
            );
        } else {
            assert!(tfs.is_empty(), "window {at} drawn again, untagged: {tfs:?}");
        }
    }
    assert_eq!(waited.len(), 1, "one window waits: {waited:?}");

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// The GPU times of an expo of 12 groups and 20 windows (600x400, opaque) on a 3840x2160
/// output at 1.5 (m4-plan 6.3; ADR-027 decision 12's table), drawn in full, over `openings`
/// openings: each opening's costliest frame among its first ones (144 Hz apart from its
/// start), which draw the windows' raw layers (let go of before each opening, as a
/// session's maintenance does) and thumbnails a few a frame ([`NEW_THUMBNAILS_PER_FRAME`];
/// Layer + MipGen + scene; budget 2.5 ms), and the scene of the steady frames after them
/// (budget 1.5 ms).
fn expo_times(
    gpu: &mut GpuFixture,
    openings: usize,
) -> (Vec<koke_render::PassTimes>, Vec<Duration>) {
    gpu.fixture().bypass_trial_markers();
    product(gpu.fixture());
    gpu.set_output(3840, 2160, Scale120::from_wire(180).expect("a scale"));
    let mut client = gpu.fixture().connect().expect("a client");
    let ids = map_white(gpu, &mut client, 20, (600, 400));
    for (i, &id) in ids.iter().enumerate() {
        let (col, row) = ((i % 5) as f64, (i / 5) as f64);
        gpu.fixture()
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::Place(
                id,
                rect(100.0 + col * 480.0, 100.0 + row * 300.0, 600.0, 400.0),
            )));
    }
    let groups: Vec<(WindowId, u32)> = ids
        .iter()
        .enumerate()
        .map(|(i, &id)| (id, (i % 12) as u32 + 1))
        .collect();
    group(gpu, &groups);
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(gpu.present());
    gpu.read_output();

    let (mut first, mut steady) = (Vec::new(), Vec::new());
    for _ in 0..openings {
        gpu.forget_window_layers();
        let start = MonotonicClock.now();
        gpu.fixture().key_combo(&[KEY_LEFTMETA, KEY_E]);
        let mut frames = Vec::new();
        while gpu.thumbnails_kept() < ids.len() {
            let target = after(
                start,
                Duration::from_micros(6944 * (frames.len() as u64 + 1)),
            );
            frames.push(gpu.present_measured_passes_at(target));
            assert!(frames.len() <= ids.len(), "every thumbnail drawn");
        }
        let costliest = frames
            .into_iter()
            .max_by_key(drawing)
            .expect("a first frame");
        first.push(costliest);
        steady.extend((0..12).skip(2).map(|i| {
            gpu.present_measured_passes_at(after(start, ZOOM + Duration::from_millis(10 + i)))
                .scene
        }));
        gpu.fixture().key_combo(&[KEY_ESC]);
        let closed = MonotonicClock.now();
        assert!(gpu.present_at(after(closed, ZOOM + Duration::from_millis(5))));
        assert_eq!(gpu.thumbnails_kept(), 0, "let go once the expo closed");
    }
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    (first, steady)
}

/// The median of `times`.
fn median(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

/// What drawing the thumbnails took in `first`: its layers, mips and scene.
fn drawing(first: &koke_render::PassTimes) -> Duration {
    first.layer.unwrap_or_default() + first.mip_gen.unwrap_or_default() + first.scene
}

/// m4-plan 6.3 (ADR-027 decision 12's table): [`expo_times`] once, validated. The validation
/// is on and the user's desktop shares the GPU: printed for the record; a tenfold overrun
/// fails.
#[test]
fn the_expo_time_against_its_budget() {
    let mut gpu = GpuFixture::new("the_expo_time_against_its_budget");
    let (first, steady) = expo_times(&mut gpu, 1);
    let first = first[0];
    let (drawing, steady) = (drawing(&first), median(steady));
    eprintln!(
        "expo, 12 groups, 20 windows, 4K at 1.5, validated: drawing the thumbnails \
         {drawing:?} (layer {:?}, mip-gen {:?}, scene {:?}; budget 2.5 ms), steady {steady:?} \
         (budget 1.5 ms)",
        first.layer, first.mip_gen, first.scene
    );
    assert!(first.mip_gen.is_some(), "{first:?}");
    assert!(drawing < Duration::from_millis(25), "{drawing:?}");
    assert!(steady < Duration::from_millis(15), "{steady:?}");
    gpu.settle();
    gpu.finish();
}

/// J-1163: [`expo_times`] over five openings without validation (its CPU time would swamp
/// the GPU's; the validated test above checks the same scene), the medians against the
/// budgets. The user's desktop may share the GPU: printed for the record (ADR-027's addendum
/// and the plan keep the numbers); a tenfold overrun fails.
#[test]
fn the_expo_first_frame_without_validation_against_its_budget() {
    let mut gpu =
        GpuFixture::for_timing("the_expo_first_frame_without_validation_against_its_budget");
    let (first, steady) = expo_times(&mut gpu, 5);
    let pass = |f: fn(&koke_render::PassTimes) -> Duration| median(first.iter().map(f).collect());
    let layer = pass(|t| t.layer.unwrap_or_default());
    let mip_gen = pass(|t| t.mip_gen.unwrap_or_default());
    let scene = pass(|t| t.scene);
    let each: Vec<Duration> = first.iter().map(drawing).collect();
    let all = median(each.clone());
    let steady = median(steady);
    eprintln!(
        "expo, 12 groups, 20 windows, 4K at 1.5, without validation (medians of 5 openings): \
         the first frame {all:?} (layer {layer:?}, mip-gen {mip_gen:?}, scene {scene:?}; \
         budget 2.5 ms; each {each:?}), steady {steady:?} (budget 1.5 ms)"
    );
    assert!(all < Duration::from_millis(25), "{all:?}");
    assert!(steady < Duration::from_millis(15), "{steady:?}");
    gpu.settle();
    gpu.finish();
}
