// SPDX-License-Identifier: GPL-3.0-or-later
//! Wayfire's expo against the headless fixture (m4-plan E9's L2), on the product path (O4's
//! stage 3: the default package's declared expo, `Expo.cs`): it opens on the grid of the
//! output's groups, its windows (those of hidden groups too) drawn small in their tiles; the
//! keys, the pointer and a click choose; the policy's answer switches the group, its refusal
//! zooms back; Escape, the lock and the input timer end it. Today's numbers (the tiles'
//! layout, the background, the brightness) are today's Rust expo's, which stays as the parity
//! tool's reference (`parity::expo_tests`).
//!
//! Known differences of the declared expo (judgment-log appendix A, "O4 の段 2 の開いた点"),
//! each held here: a digit moves the choice to its cell and Return chooses it (E4: today's
//! digit chooses at once); the input timer moves it on every 50 ms while it moves (today's
//! once, past the zoom's end: either way it is Active once the zoom ended, with no frame).

use std::time::Duration;

use koke_policy::contract::{
    Command, GridCell, GroupDecl, GroupId as PolicyGroupId, PolicyOutputId,
};
use koke_time::{Clock as _, MonoTime};

use super::expo::{BACKGROUND, INACTIVE_BRIGHTNESS, Layout, OFFSET, ZOOM};
use super::product_tests::{EXPO, Thumbnail, background, product, shows_a_mode, thumbnails};
use super::{Asked, Choice, Phase};
use crate::app::clock::MonotonicClock;
use crate::app::policy::bridge::policy_window;
use crate::elements::scene::SceneSnapshot;
use crate::testkit::client::TestClient;
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{
    BTN_LEFT, KEY_6, KEY_E, KEY_ENTER, KEY_ESC, KEY_LEFTMETA, KEY_RIGHT,
};
use crate::wm::WindowId;
use crate::wm::groups::GroupId;

/// The fixture's output (1280x800 at the origin).
const W: f64 = 1280.0;
const H: f64 = 800.0;

fn after(t: MonoTime, d: Duration) -> MonoTime {
    t.checked_add(d).expect("a time")
}

/// A fixture with Wayfire's 4x3 grid of groups 1–12 (row by row) and three windows: `a` of
/// group 1, which the output shows, `b` of group 2 and `c` of group 6; the heavy effects'
/// trial markers bypassed (the expo runs).
fn desk() -> (Fixture, TestClient, [WindowId; 3]) {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.bypass_trial_markers();
    product(&mut fixture);
    populate(fixture)
}

fn populate(mut fixture: Fixture) -> (Fixture, TestClient, [WindowId; 3]) {
    let mut client = fixture.connect().expect("a client");
    for _ in 0..3 {
        fixture.map_toplevel(&mut client).expect("a toplevel");
    }
    let mut ids: Vec<WindowId> = fixture.state().windows().iter().map(|(id, _)| id).collect();
    ids.sort();
    let [a, b, c] = ids[..] else {
        panic!("three windows: {ids:?}");
    };
    let output = PolicyOutputId(fixture.output_id().0);
    let groups = (0..12)
        .map(|i| GroupDecl {
            id: PolicyGroupId(i + 1),
            name: format!("{}", i + 1),
            output: None,
            cell: Some(GridCell {
                column: i % 4,
                row: i / 4,
            }),
        })
        .collect();
    let set = |id, group| Command::SetGroup {
        id: policy_window(id),
        group: Some(PolicyGroupId(group)),
    };
    fixture.state_mut().apply_commands(
        vec![
            Command::DeclareGroups(groups),
            set(a, 1),
            set(b, 2),
            set(c, 6),
            Command::ActivateGroup {
                output,
                group: PolicyGroupId(1),
                transition: None,
            },
        ],
        2,
    );
    fixture.roundtrip(&mut client).expect("a roundtrip");
    (fixture, client, [a, b, c])
}

/// Presses Mod+E: the expo opens; a time at or after the one it opened at (just after the
/// press): its zoom has ended [`ZOOM`] after it, however long the press took (a loaded
/// machine's).
fn open(fixture: &mut Fixture) -> MonoTime {
    fixture.key_combo(&[KEY_LEFTMETA, KEY_E]);
    MonotonicClock.now()
}

/// The scene of the fixture's output for `target`.
fn scene(fixture: &mut Fixture, target: MonoTime) -> SceneSnapshot {
    let output = fixture.output_id();
    fixture.state_mut().scene_at(output, target)
}

/// The thumbnail of `id`'s window in `scene`.
fn miniature(fixture: &Fixture, scene: &SceneSnapshot, id: WindowId) -> Thumbnail {
    let output = fixture.output_id();
    thumbnails(fixture.state(), scene, output)
        .into_iter()
        .find(|t| t.window == id)
        .expect("its miniature")
}

/// The fixture output's layout of the 4x3 grid.
fn layout() -> Layout {
    let area = koke_geom::Rect::new(
        koke_geom::Point::new(0.0, 0.0),
        koke_geom::Size::new(W, H).expect("a size"),
    )
    .expect("a rect");
    Layout::new(area, 4, 3, OFFSET).expect("a layout")
}

#[test]
fn pad_expo_follows_the_fingers_then_stays_open_for_a_choice() {
    use crate::app::clock::pinned::Pin;

    let (mut fixture, _client, [a, _, _]) = desk();
    let output = fixture.output_id();
    let now = MonotonicClock.now();
    let pin = Pin::at(now);
    assert!(fixture.state_mut().begin_pad_expo());
    assert_eq!(fixture.state().overview_shown(), Some((EXPO, output)));
    assert!(!fixture.state_mut().begin_pad_expo());
    fixture.key_combo(&[KEY_RIGHT]);
    fixture.key_combo(&[KEY_ENTER]);
    assert_eq!(fixture.state().overview_phase(), Phase::Opening);
    assert_eq!(
        fixture.state().windows().shown_group(output),
        Some(GroupId(1))
    );
    let shrink = layout().tile((0, 0)).width() / W;
    let held = after(now, ZOOM * 3);
    pin.set(held);
    for (progress, expected) in [(-0.1, 0.0), (1.2, 1.0), (0.5, 0.5), (f64::NAN, 0.5)] {
        fixture.state_mut().update_pad_expo(progress);
        let frame = scene(&mut fixture, held);
        let scale = miniature(&fixture, &frame, a).scale();
        let expected_scale = shrink / (shrink + (1.0 - shrink) * expected);
        assert!((scale - expected_scale).abs() < 1e-6, "{progress}: {scale}");
        assert_eq!(fixture.state().overview_phase(), Phase::Opening);
        assert_eq!(fixture.state().overview_deadline(), None);
        assert!(!fixture.state().overview_needs_frame(output));
    }
    let before = scene(&mut fixture, held);
    fixture.state_mut().end_pad_expo(true);
    fixture.state_mut().update_pad_expo(0.0);
    fixture.state_mut().end_pad_expo(false);
    let first = scene(&mut fixture, held);
    let middle = scene(&mut fixture, after(held, ZOOM / 2));
    let before = miniature(&fixture, &before, a).scale();
    let middle = miniature(&fixture, &middle, a).scale();
    assert_eq!(miniature(&fixture, &first, a).scale(), before);
    assert!(shrink < middle && middle < before);
    pin.set(after(held, ZOOM));
    scene(&mut fixture, MonotonicClock.now());
    assert_eq!(fixture.state().overview_phase(), Phase::Active);
    fixture.key_combo(&[KEY_RIGHT]);
    fixture.key_combo(&[KEY_ENTER]);
    assert_eq!(
        fixture.state().windows().shown_group(output),
        Some(GroupId(2))
    );
}

#[test]
fn pad_expo_cancel_returns_from_the_current_zoom_on_both_paths() {
    use crate::app::clock::pinned::Pin;

    for declared in [true, false] {
        let mut fixture = Fixture::new().expect("a fixture");
        fixture.bypass_trial_markers();
        if declared {
            product(&mut fixture);
        }
        let (mut fixture, _client, [a, _, _]) = populate(fixture);
        let output = fixture.output_id();
        let now = MonotonicClock.now();
        let pin = Pin::at(now);
        assert!(fixture.state_mut().begin_pad_expo());
        let first = scene(&mut fixture, now);
        assert!((miniature(&fixture, &first, a).scale() - 1.0).abs() < 1e-6);
        assert!(!fixture.state().overview_needs_frame(output));
        fixture.state_mut().update_pad_expo(0.4);
        let held = after(now, ZOOM * 3);
        pin.set(held);
        let frame = scene(&mut fixture, held);
        let scale = miniature(&fixture, &frame, a).scale();
        assert_eq!(fixture.state().overview_phase(), Phase::Opening);
        assert_eq!(fixture.state().overview_deadline(), None);
        fixture.state_mut().end_pad_expo(false);
        assert_eq!(
            fixture.state().overview_phase(),
            Phase::Closing(super::Closing::Cancelled)
        );
        let first = scene(&mut fixture, held);
        assert_eq!(miniature(&fixture, &first, a).scale(), scale);
        let middle = scene(&mut fixture, after(held, ZOOM / 2));
        let middle = miniature(&fixture, &middle, a).scale();
        assert!(scale < middle && middle < 1.0);
        fixture.state_mut().overview_due(after(held, ZOOM));
        assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
        assert_eq!(
            fixture.state().windows().shown_group(output),
            Some(GroupId(1))
        );
        assert!(!fixture.state().overview_owns_pointer());
    }
}

#[test]
fn pad_expo_interrupted_by_escape_or_withdrawal_ignores_late_events() {
    let (mut fixture, _client, _) = desk();
    assert!(fixture.state_mut().begin_pad_expo());
    fixture.state_mut().update_pad_expo(0.7);
    fixture.key_combo(&[KEY_ESC]);
    fixture.state_mut().update_pad_expo(1.0);
    fixture.state_mut().end_pad_expo(true);
    scene(&mut fixture, after(MonotonicClock.now(), ZOOM));
    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);

    assert!(fixture.state_mut().begin_pad_expo());
    fixture
        .state_mut()
        .overview_effects_withdrawn(&[super::HeavyEffect::Expo]);
    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
    let start = open(&mut fixture);
    assert!(!fixture.state_mut().begin_pad_expo());
    fixture.state_mut().update_pad_expo(0.2);
    fixture.state_mut().end_pad_expo(false);
    scene(&mut fixture, after(start, ZOOM));
    assert_eq!(fixture.state().overview_phase(), Phase::Active);
}

#[test]
fn pad_expo_respects_the_trial_gate_and_absent_policy() {
    use crate::app::declared_copy::source::BuiltIns;

    for declared in [true, false] {
        let mut fixture = Fixture::new().expect("a fixture");
        if declared {
            product(&mut fixture);
        } else {
            fixture.bypass_trial_markers();
            fixture.state_mut().set_built_ins(BuiltIns::Retired);
        }
        let (mut fixture, _client, _) = populate(fixture);
        assert!(!fixture.state_mut().begin_pad_expo());
        assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
        assert!(!fixture.state().overview_owns_keyboard());
    }
}

#[test]
fn pad_expo_leaves_an_existing_pointer_grab_alone() {
    let (mut fixture, _client, _) = desk();
    fixture.button(BTN_LEFT, true);
    assert!(!fixture.state_mut().begin_pad_expo());
    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
    fixture.button(BTN_LEFT, false);
    assert!(fixture.state_mut().begin_pad_expo());
}

/// m4-plan E9: Mod+E opens the expo on the output's grid, from the tile of the group shown
/// (filling the output) to the whole grid over 300 ms. Its background is Wayfire's
/// `#1A1A1AFF`, opaque; each window shows small in its group's tile, those of the hidden
/// groups too, the tile of the group shown at full brightness and the others at 0.7.
#[test]
fn mod_e_opens_the_expo_on_the_grid_of_the_outputs_groups() {
    let (mut fixture, _client, [a, b, c]) = desk();
    let before = MonotonicClock.now();
    let start = open(&mut fixture);
    let output = fixture.output_id();
    assert_eq!(fixture.state().overview_shown(), Some((EXPO, output)));
    assert_eq!(fixture.state().overview_phase(), Phase::Opening);
    assert_eq!(fixture.state().keyboard_owner(), None);

    let first = scene(&mut fixture, before);
    let backdrop = background(&first).expect("a background");
    for (c, want) in backdrop.iter().zip(BACKGROUND) {
        assert!((c - want).abs() < 1e-6, "{backdrop:?}");
    }
    let declared = first.declared.as_ref().expect("the declared expo");
    assert!(declared.hides_behind());
    assert_eq!(thumbnails(fixture.state(), &first, output).len(), 3);
    let at_start = miniature(&fixture, &first, a);
    assert!(
        (at_start.scale() - 1.0).abs() < 0.05,
        "the tile shown fills the output: {}",
        at_start.scale()
    );

    let opened = scene(&mut fixture, after(start, ZOOM + Duration::from_millis(5)));
    assert_eq!(fixture.state().overview_phase(), Phase::Active);
    let tile = layout().tile((1, 0));
    let shrink = tile.width() / W;
    let mini_b = miniature(&fixture, &opened, b);
    assert!((mini_b.scale() - shrink).abs() < 1e-6, "{}", mini_b.scale());
    let rest = fixture.state().windows().rect(b).expect("b's frame");
    let drawn = mini_b.at(rest.left(), rest.top());
    assert!(
        (drawn.0 - (tile.left() + rest.left() * shrink)).abs() < 1e-6
            && (drawn.1 - (tile.top() + rest.top() * shrink)).abs() < 1e-6,
        "b in group 2's tile: {drawn:?}"
    );
    assert_eq!(miniature(&fixture, &opened, a).tint, [1.0; 4]);
    let dim = INACTIVE_BRIGHTNESS as f32;
    assert_eq!(miniature(&fixture, &opened, b).tint, [dim, dim, dim, 1.0]);
    let mut windows: Vec<WindowId> = (thumbnails(fixture.state(), &opened, output).iter())
        .map(|t| t.window)
        .collect();
    windows.sort();
    assert_eq!(windows, [a, b, c], "each window its own thumbnail");
    assert!(!fixture.state().overview_needs_frame(output), "still");
}

/// The arrows move the selection (lighting its tile over 200 ms), not past the grid's edge;
/// Return chooses it: FloatingPolicy allows the switch, the output shows the group at once,
/// with no slide under the expo, which zooms into the tile and ends.
#[test]
fn the_keys_choose_a_group_and_the_expo_zooms_into_it() {
    let (mut fixture, _client, [a, b, _]) = desk();
    let start = open(&mut fixture);
    scene(&mut fixture, after(start, ZOOM));
    let output = fixture.output_id();
    fixture.key_combo(&[KEY_RIGHT]);
    // The frame drawn last was of the zoom's end, past the key: the declared values head for
    // the key's target from no earlier than that frame (they never go back in time).
    let moved = MonotonicClock.now().max(after(start, ZOOM));
    // The product draws a frame right after an input that moves anything (`redraw_moved`):
    // the declared values head for the key's target from that frame's time (J-6964: at most a
    // refresh after the key; today's expo lit the tile from the key's own time).
    scene(&mut fixture, moved);
    let later = scene(&mut fixture, after(moved, Duration::from_millis(250)));
    assert_eq!(miniature(&fixture, &later, b).tint, [1.0; 4]);
    let dim = INACTIVE_BRIGHTNESS as f32;
    assert_eq!(miniature(&fixture, &later, a).tint, [dim, dim, dim, 1.0]);

    fixture.key_combo(&[KEY_ENTER]);
    let chose = MonotonicClock.now();
    assert_eq!(
        fixture.state().overview_phase(),
        Phase::Closing(super::machine::Closing::Chosen)
    );
    assert_eq!(
        fixture.state().windows().shown_group(output),
        Some(GroupId(2)),
        "FloatingPolicy allowed the switch"
    );
    assert_eq!(fixture.state_mut().fx_mut().slide_started(output), None);
    assert!(fixture.state().overview_owns_keyboard(), "until it closed");
    let closing = scene(&mut fixture, after(chose, Duration::from_millis(100)));
    assert!(shows_a_mode(&closing));
    fixture.key_combo(&[KEY_ESC]);
    assert_eq!(
        fixture.state().overview_phase(),
        Phase::Closing(super::machine::Closing::Chosen),
        "Escape while it closes changes nothing"
    );
    let end = scene(&mut fixture, after(chose, ZOOM + Duration::from_millis(5)));
    assert!(!shows_a_mode(&end));
    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
    assert_eq!(
        fixture.state().windows().shown_group(output),
        Some(GroupId(2))
    );
    assert!(fixture.state().windows().is_shown(b));
}

/// Wayfire's keys 1–9 choose the n-th group of the grid, row by row: 6 is group 6. The
/// declared expo's digit moves the choice there, and Return chooses it (E4, J-6960's class:
/// today's digit chose at once).
#[test]
fn a_digit_chooses_the_groups_cell() {
    let (mut fixture, _client, [_, _, c]) = desk();
    open(&mut fixture);
    fixture.key_combo(&[KEY_6]);
    let output = fixture.output_id();
    assert_eq!(
        fixture.state().windows().shown_group(output),
        Some(GroupId(1)),
        "E4: the digit only moves the choice"
    );
    fixture.key_combo(&[KEY_ENTER]);
    assert_eq!(
        fixture.state().windows().shown_group(output),
        Some(GroupId(6))
    );
    assert!(fixture.state().windows().is_shown(c));
}

#[test]
fn expo_picks_the_turned_frame_instead_of_its_old_rectangle() {
    use crate::app::policy::bridge::Effect;
    use crate::wm::ops::WmOp;
    use koke_geom::{Point, Rect};

    let (mut fixture, _client, [_, _, c]) = desk();
    let size = fixture.state().windows().rect(c).unwrap().size();
    let rest = Rect::new(Point::new(200.0, 200.0), size).unwrap();
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(c, rest)));
    fixture
        .state_mut()
        .fx_mut()
        .set_rotation(c, std::f64::consts::FRAC_PI_2);
    let start = open(&mut fixture);
    scene(&mut fixture, after(start, ZOOM));
    let tile = layout().tile((1, 1));
    let scale = tile.width() / W;
    let pick = |x, y| {
        let at = Point::new(tile.left() + x * scale, tile.top() + y * scale);
        fixture.state().declared_clicked(at).unwrap().2
    };
    let x = rest.left() + rest.width() / 2.0;
    let y = rest.top() + rest.height() / 2.0;
    let offset = (rest.width() + rest.height()) / 4.0;
    assert!(rest.width() > rest.height());
    assert_eq!(pick(x, y - offset), Some(c));
    assert_eq!(pick(x - offset, y), None);
}

/// A click on a window in its tile asks the policy to activate it from the overview
/// (FloatingPolicy allows it): it takes the focus and its group shows. The pointer over a
/// tile selects it.
#[test]
fn a_click_on_a_window_activates_it_and_shows_its_group() {
    let (mut fixture, _client, [_, _, c]) = desk();
    let start = open(&mut fixture);
    scene(&mut fixture, after(start, ZOOM));
    let rest = fixture.state().windows().rect(c).expect("c's frame");
    let tile = layout().tile((1, 1));
    let shrink = tile.width() / W;
    let at = (
        tile.left() + (rest.left() + rest.width() / 2.0) * shrink,
        tile.top() + (rest.top() + rest.height() / 2.0) * shrink,
    );
    fixture.pointer_at(at.0, at.1);
    let shown = fixture.state().open_declared(fixture.output_id());
    let chosen = shown.expect("the expo").chosen();
    assert_eq!(
        chosen,
        Some(super::declared::mode::ItemId::Group(GroupId(6))),
        "the pointer selects the tile (cell (1, 1))"
    );
    fixture.button(BTN_LEFT, true);
    fixture.button(BTN_LEFT, false);
    let output = fixture.output_id();
    assert_eq!(fixture.state().windows().focus(), Some(c));
    assert_eq!(
        fixture.state().windows().shown_group(output),
        Some(GroupId(6))
    );
    // A click on a tile's empty part chooses its group.
    let (mut fixture, _client, _) = desk();
    let start = open(&mut fixture);
    scene(&mut fixture, after(start, ZOOM));
    let tile = layout().tile((3, 2));
    fixture.pointer_at(tile.right() - 2.0, tile.bottom() - 2.0);
    fixture.button(BTN_LEFT, true);
    fixture.button(BTN_LEFT, false);
    let output = fixture.output_id();
    assert_eq!(
        fixture.state().windows().shown_group(output),
        Some(GroupId(12))
    );
}

/// Escape closes without a choice: the expo zooms back into the tile of the group shown,
/// which stays.
#[test]
fn escape_zooms_back_into_the_group_shown() {
    let (mut fixture, _client, _) = desk();
    let start = open(&mut fixture);
    scene(&mut fixture, after(start, ZOOM));
    fixture.key_combo(&[KEY_RIGHT]);
    fixture.key_combo(&[KEY_ESC]);
    let cancelled = MonotonicClock.now();
    assert_eq!(
        fixture.state().overview_phase(),
        Phase::Closing(super::machine::Closing::Cancelled)
    );
    let end = scene(&mut fixture, after(cancelled, ZOOM));
    assert!(!shows_a_mode(&end));
    let output = fixture.output_id();
    assert_eq!(
        fixture.state().windows().shown_group(output),
        Some(GroupId(1))
    );
}

/// The policy's refusal of the switch asked turns the closing back into the tile of the
/// group shown, from where the zoom is.
#[test]
fn a_refused_choice_zooms_back_into_the_group_shown() {
    let (mut fixture, _client, _) = desk();
    let start = open(&mut fixture);
    scene(&mut fixture, after(start, ZOOM));
    let output = fixture.output_id();
    let choice = Choice::Group {
        output,
        group: GroupId(2),
    };
    let state = fixture.state_mut();
    state.declared_ask_unanswered(choice);
    assert_eq!(
        state.overview_phase(),
        Phase::Closing(super::machine::Closing::Chosen)
    );
    state.overview_answered(Asked::Group(output, GroupId(3)), false);
    assert_eq!(
        state.overview_phase(),
        Phase::Closing(super::machine::Closing::Chosen),
        "another answer is not the choice's"
    );
    state.overview_answered(Asked::Group(output, GroupId(2)), false);
    assert_eq!(
        state.overview_phase(),
        Phase::Closing(super::machine::Closing::Cancelled)
    );
    let refused = MonotonicClock.now();
    let end = scene(&mut fixture, after(refused, ZOOM));
    assert!(!shows_a_mode(&end));
    assert_eq!(
        fixture.state().windows().shown_group(output),
        Some(GroupId(1))
    );
}

/// The lock ends the expo at once: the next frame shows the lock, nothing of the expo.
#[test]
fn the_lock_ends_the_expo_at_once() {
    let (mut fixture, _client, _) = desk();
    let mut locker = fixture.connect().expect("a lock client");
    let start = open(&mut fixture);
    locker.lock_session().expect("a lock");
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
    assert!(fixture.state().overview.declared.is_none());
    let locked = scene(&mut fixture, after(start, Duration::from_millis(10)));
    assert!(!shows_a_mode(&locked) && locked.lock.is_some());
}

/// Without a frame (the output does not draw), the input timer ends the opening and the
/// closing past their ends (the declared expo's timer fires every 50 ms while it moves: the
/// clock is pinned to each deadline in turn).
#[test]
fn the_input_timer_moves_the_expo_on_without_frames() {
    use crate::app::clock::pinned::Pin;
    let (mut fixture, _client, _) = desk();
    let pin = Pin::at(MonotonicClock.now());
    open(&mut fixture);
    let fire = |fixture: &mut Fixture, until: Phase| {
        for _ in 0..40 {
            if fixture.state().overview_phase() == until {
                return;
            }
            let deadline = fixture.state().input_deadline().expect("a deadline");
            pin.set(deadline);
            crate::app::input::repeat(fixture.state_mut(), deadline);
        }
        panic!("the input timer never moved it to {until:?}");
    };
    fire(&mut fixture, Phase::Active);
    assert_eq!(fixture.state().input_deadline(), None);
    fixture.key_combo(&[KEY_ESC]);
    fire(&mut fixture, Phase::Inactive);
}

/// No expo opens on an output without a grid of groups (no policy declared one).
#[test]
fn no_expo_opens_without_a_grid_of_groups() {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.bypass_trial_markers();
    product(&mut fixture);
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    open(&mut fixture);
    assert_eq!(fixture.state().overview_shown(), None);
}

/// CP-M4-4 R3-2: the expo lays its grid out on its output's area as it opened: a change of
/// that output (its position, size or scale) while it is open ends it at once, giving the
/// input back; the output drawn anew shows no expo.
#[test]
fn a_change_of_its_output_ends_the_expo() {
    use koke_geom::{OutputFrame, Point, Scale120};
    let changes: [fn(OutputFrame) -> OutputFrame; 3] = [
        |f| {
            OutputFrame::new(Point::new(0, 100), f.mode_size(), f.scale(), f.transform())
                .expect("moved")
        },
        |f| {
            OutputFrame::new(
                f.origin(),
                koke_geom::Size::new(1024, 768).expect("a size"),
                f.scale(),
                f.transform(),
            )
            .expect("smaller")
        },
        |f| {
            let scale = Scale120::from_wire(240).expect("a scale");
            OutputFrame::new(f.origin(), f.mode_size(), scale, f.transform()).expect("scaled")
        },
    ];
    for (n, change) in changes.into_iter().enumerate() {
        for opened in [false, true] {
            let (mut fixture, _client, _) = desk();
            let start = open(&mut fixture);
            if opened {
                scene(&mut fixture, after(start, ZOOM + Duration::from_millis(5)));
                assert_eq!(fixture.state().overview_phase(), Phase::Active);
            }
            let output = fixture.output_id();
            let frame = fixture.state().output_frame(output).expect("its frame");
            fixture.change_output(change(frame));
            assert_eq!(
                fixture.state().overview_phase(),
                Phase::Inactive,
                "change {n}, opened {opened}"
            );
            assert!(!shows_a_mode(&scene(&mut fixture, MonotonicClock.now())));
        }
    }
}

/// CP-M4-4 R3-3: the expo's grid is the groups' cells as it opened: groups declared anew
/// while it is open end it at once when the output's grid is another (a group taken away or
/// added, a cell moved), not when only a name changed.
#[test]
fn groups_declared_anew_end_the_expo_when_the_grid_changed() {
    let decl = |i: u32, name: String, cell: (u32, u32)| GroupDecl {
        id: PolicyGroupId(i),
        name,
        output: None,
        cell: Some(GridCell {
            column: cell.0,
            row: cell.1,
        }),
    };
    let wayfire = |i: u32| decl(i, format!("{i}"), ((i - 1) % 4, (i - 1) / 4));
    let declared: [(&str, Vec<GroupDecl>, bool); 4] = [
        (
            "renamed",
            (1..=12)
                .map(|i| decl(i, format!("ws {i}"), ((i - 1) % 4, (i - 1) / 4)))
                .collect(),
            false,
        ),
        ("one gone", (1..=11).map(wayfire).collect(), true),
        ("one more", (1..=13).map(wayfire).collect(), true),
        (
            "a cell moved",
            (1..=12)
                .map(|i| {
                    if i == 12 {
                        decl(12, "12".into(), (3, 3))
                    } else {
                        wayfire(i)
                    }
                })
                .collect(),
            true,
        ),
    ];
    for (what, groups, ends) in declared {
        let (mut fixture, _client, _) = desk();
        open(&mut fixture);
        fixture
            .state_mut()
            .apply_commands(vec![Command::DeclareGroups(groups)], 2);
        let phase = fixture.state().overview_phase();
        if ends {
            assert_eq!(phase, Phase::Inactive, "{what}");
        } else {
            assert_eq!(phase, Phase::Opening, "{what}");
        }
    }
}
