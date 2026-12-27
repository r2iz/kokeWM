// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: O4's open points of the declared modes (judgment-log appendix A, "O2、O3 の段 1/段 2 の
//! 開いた点" and "O1 の段 2 の開いた点"), each on a world of the parity tool's (a fixture and a
//! host of the fourth stage): a grid with holes (J-6687), the paging origin of a source other
//! than a group row (J-6818), and a declared key with no `config_action` (J-6796).

use koke_policy::contract::ui::UiAnimation;
use koke_policy::contract::{
    ActivationSource, BindingFlags, Command, DeclareOverview, GridCell, GroupDecl,
    GroupId as PolicyGroupId, GroupSwitchCause, IrProgram, IrSymbol, OverviewAction, OverviewBody,
    OverviewClosing, OverviewDrag, OverviewEntry, OverviewInput, OverviewModeId, OverviewNode,
    OverviewOpener, OverviewPaging, OverviewSnap, OverviewSource, OverviewSymbol, OverviewTrigger,
    OverviewView, SnapEdge,
};
use koke_time::Clock as _;

use crate::app::clock::MonotonicClock;
use crate::app::overview::Mode;
use crate::app::overview::declared::check::ENTRY;
use crate::app::overview::declared::mode::ItemId;
use crate::app::overview::modes::OpenState;
use crate::app::overview::parity::world::{GroupSpec, Side, Step, Visibility, WindowSpec, World};
use crate::fx::declared::kir::Kir;
use crate::testkit::fixture::OutputSpec;
use crate::testkit::input_codes::{BTN_LEFT, KEY_DOWN, KEY_E, KEY_ENTER, KEY_LEFTMETA};
use crate::testkit::log_capture::capture;
use crate::wm::groups::GroupId;

/// A frame whose node for each item is the whole 1280x800 output moved right by INDEX × 10.
fn index_frame() -> IrProgram {
    let mut kir = Kir::new(12, 1);
    let index = kir.input(0);
    let ten = kir.constant(10.0);
    let x = kir.mul(index, ten);
    let mut regs: Vec<u16> = [1280.0, 0.0].into_iter().map(|v| kir.constant(v)).collect();
    regs.push(x);
    regs.extend(
        [0.0, 800.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 0.0]
            .into_iter()
            .map(|v| kir.constant(v)),
    );
    for (slot, reg) in regs.into_iter().enumerate() {
        kir.store(u16::try_from(slot).expect("a slot"), reg);
    }
    IrProgram {
        code: kir.bytes(ENTRY),
        inputs: vec![IrSymbol::Overview(OverviewSymbol::Index)],
    }
}

/// Mode 1 over `source`, opened by `entry`, a node of GROUP for each item at INDEX × 10.
fn mode(source: OverviewSource, entry: OverviewEntry) -> DeclareOverview {
    DeclareOverview {
        id: OverviewModeId(1),
        body: Some(OverviewBody {
            entry: Some(entry),
            source,
            closing: OverviewClosing::AtOnce,
            holds_modifiers: false,
            shows_group_switch: false,
            group_cause: GroupSwitchCause::Expo,
            window_source: ActivationSource::Overview,
            background: 0,
            nodes: vec![OverviewNode {
                view: OverviewView::Group,
                for_each: true,
                transform: 0,
                tint: Some(9),
                panels: false,
                depth: Some(11),
            }],
            frame: Some(index_frame()),
            inputs: Vec::new(),
            drag: None,
            wheel: None,
            open_animation: Some(UiAnimation::None),
            mode_values: Vec::new(),
            item_values: Vec::new(),
            background_from_config: None,
            open_animation_from_config: None,
            pointer_chooses: false,
        }),
        default_package: false,
        revision: 1,
    }
}

/// config.toml's `expo` (Super+E) opens it.
fn expo_entry() -> OverviewEntry {
    OverviewEntry {
        kind: OverviewOpener::Key("Super+E".into()),
        flags: BindingFlags::default(),
        config_action: Some("expo".into()),
    }
}

fn batch(modes: Vec<DeclareOverview>) -> Vec<Command> {
    let mut batch = vec![Command::ResetDeclarations];
    batch.extend(
        modes
            .into_iter()
            .map(|m| Command::DeclareOverview(Box::new(m))),
    );
    batch
}

/// One 1280x800 output; groups at `cells` (id, column, row), `shown` shown; a window `a` in
/// the shown group.
fn world(cells: &[(u32, u32, u32)], shown: u32) -> World {
    World {
        outputs: vec![OutputSpec {
            mode: (1280, 800),
            scale: 120,
        }],
        groups: (cells.iter())
            .map(|&(id, c, r)| GroupSpec {
                id,
                cell: Some((c, r)),
                output: None,
            })
            .collect(),
        windows: vec![WindowSpec {
            name: "a",
            rect: (100.0, 100.0, 300.0, 200.0),
            group: Some(shown),
            shown: Visibility::Shown,
        }],
        shown: vec![(0, shown)],
        config: None,
    }
}

fn side(world: &World, modes: Vec<DeclareOverview>) -> Side {
    Side::new(world, batch(modes), MonotonicClock.now())
}

fn super_e(side: &mut Side) {
    for step in [
        Step::Pointer(640.0, 400.0),
        Step::Key(KEY_LEFTMETA, true),
        Step::Key(KEY_E, true),
        Step::Key(KEY_E, false),
        Step::Key(KEY_LEFTMETA, false),
    ] {
        side.step(&step);
    }
}

/// J-6687: a grid with holes lays out as today's expo: each item's INDEX is its cell's number
/// row by row (holes counted) over COLUMNS, so a frame places its tile from INDEX, ROWS and
/// COLUMNS; a group that shares a cell with one declared before it is not an item (today's
/// expo: the first group of a cell holds it).
#[test]
fn a_grid_with_holes_indexes_its_items_by_their_cells() {
    // Groups 1 (0, 0), 2 (2, 0), 3 (1, 1), and 4 at (0, 0) after group 1.
    let world = world(&[(1, 0, 0), (2, 2, 0), (3, 1, 1), (4, 0, 0)], 1);
    let mut side = side(&world, vec![mode(OverviewSource::GroupGrid, expo_entry())]);
    let output = side.fixture.output_id();
    let open = OpenState {
        open: 1.0,
        ..OpenState::default()
    };
    let frame = (side.fixture.state_mut())
        .declared_overview_frame(OverviewModeId(1), output, &open)
        .expect("the frame");
    let ids: Vec<ItemId> = frame.items.iter().map(|i| i.id).collect();
    assert_eq!(
        ids,
        [GroupId(1), GroupId(2), GroupId(3)].map(ItemId::Group),
        "group 4 shares group 1's cell"
    );
    let mut xs: Vec<(usize, f64)> = (frame.draws().iter())
        .map(|n| (n.item.expect("an item").0, n.transform.rows()[0][2]))
        .collect();
    xs.sort_by_key(|&(i, _)| i);
    assert_eq!(
        xs,
        [(0, 0.0), (1, 20.0), (2, 40.0)],
        "cells 0, 2 and 4 of 3 columns"
    );
}

/// J-6687: the open mode's CHOICE is the chosen item's INDEX (its cell's number): opened on
/// group 3 at (1, 1) of a 3-column grid, CHOICE reads 4.
#[test]
fn an_open_grid_s_choice_is_its_cell_s_number() {
    let world = world(&[(1, 0, 0), (2, 2, 0), (3, 1, 1)], 3);
    let mut side = side(&world, vec![mode(OverviewSource::GroupGrid, expo_entry())]);
    super_e(&mut side);
    let output = side.fixture.output_id();
    assert_eq!(
        side.fixture.state().overview_shown(),
        Some((Mode::Declared(1), output))
    );
    let open = side.fixture.state().open_declared(output).expect("open");
    assert_eq!(open.choice(), 2, "the third item");
    let state = open.state_at(MonotonicClock.now());
    assert_eq!((state.choice, state.choice_motion), (4.0, 4.0));
}

/// J-6687: when a grid's items change under an open mode that keeps going (closing, waiting
/// for the policy's answer: groups declared anew do not end it then), CHOICE_MOTION stays on
/// the chosen item's INDEX as the items are now: group 4 at (0, 1) of 3 columns is INDEX 3
/// before group 2 goes and after it.
#[test]
fn the_choice_s_motion_follows_its_item_s_cell_when_the_grid_s_items_change() {
    let world = world(&[(1, 0, 0), (2, 1, 0), (3, 2, 0), (4, 0, 1)], 1);
    let mut asks = mode(OverviewSource::GroupGrid, expo_entry());
    let body = asks.body.as_mut().expect("a body");
    body.closing = OverviewClosing::AfterMotionAndAnswer;
    body.inputs = vec![
        OverviewInput {
            on: OverviewTrigger::Key("Down".into()),
            action: Some(OverviewAction::Direction(SnapEdge::Bottom)),
        },
        OverviewInput {
            on: OverviewTrigger::Key("Return".into()),
            action: Some(OverviewAction::ShowGroup),
        },
    ];
    let mut side = side(&world, vec![asks]);
    super_e(&mut side);
    let output = side.fixture.output_id();
    for step in [
        Step::Key(KEY_DOWN, true),
        Step::Key(KEY_DOWN, false),
        Step::Key(KEY_ENTER, true),
        Step::Key(KEY_ENTER, false),
        Step::At(16),
    ] {
        side.step(&step);
    }
    let read = |side: &Side| {
        let open = side.fixture.state().open_declared(output).expect("open");
        let state = open.state_at(MonotonicClock.now());
        (open.choice(), state.choice, state.choice_motion)
    };
    assert_eq!(read(&side), (3, 3.0, 3.0), "group 4 chosen, closing");
    let cell = |id: u32, column: u32, row: u32| GroupDecl {
        id: PolicyGroupId(id),
        name: format!("{id}"),
        output: None,
        cell: Some(GridCell { column, row }),
    };
    side.send(vec![Command::DeclareGroups(vec![
        cell(1, 0, 0),
        cell(3, 2, 0),
        cell(4, 0, 1),
    ])]);
    side.step(&Step::At(32));
    assert_eq!(
        read(&side),
        (2, 3.0, 3.0),
        "group 4 is item 2 now, still cell 3"
    );
}

/// A mode whose drag pages through four groups, opened by its key on the third.
fn on_the_third_page() -> Side {
    let world = world(&[(1, 0, 0), (2, 1, 0), (3, 2, 0), (4, 3, 0)], 3);
    let mut paged = mode(OverviewSource::GroupGrid, expo_entry());
    paged.body.as_mut().expect("a body").drag = Some(OverviewDrag {
        scale_x: 0.01,
        scale_y: None,
        scale_x_from_config: None,
        scale_y_from_config: None,
        min_y: None,
        max_y: None,
        snap_to: Some(OverviewSnap::Pages(OverviewPaging {
            period: 4.0,
            reversed: false,
        })),
        snap_animation: Some(UiAnimation::None),
        snap_animation_from_config: None,
        on_release: None,
    });
    let mut side = side(&world, vec![paged]);
    super_e(&mut side);
    side
}

/// The press that turned the mode is taken back: it stays open where it was, and the next one
/// pages on from there.
#[test]
fn a_drag_whose_press_is_taken_back_keeps_the_choice() {
    let mut side = on_the_third_page();
    let output = side.fixture.output_id();
    let at = |side: &Side| {
        let open = side.fixture.state().open_declared(output).expect("open");
        (open.choice(), open.state_at(MonotonicClock.now()).drag_x)
    };
    let before = at(&side);
    assert_eq!(before.0, 2);
    side.step(&Step::Button(BTN_LEFT, true));
    side.step(&Step::Pointer(740.0, 400.0));
    side.fixture.state_mut().overview_press_forgotten();
    assert_eq!(at(&side), before);
    side.step(&Step::Button(BTN_LEFT, false));
    assert_eq!(at(&side), before, "the button up is nobody's");
    side.step(&Step::Button(BTN_LEFT, true));
    side.step(&Step::Pointer(840.0, 400.0));
    side.step(&Step::Button(BTN_LEFT, false));
    assert_eq!(at(&side).0, 3, "a page on");
}

/// J-6818: paging pages from the item chosen at the open for every source: a group grid opened
/// on its third group, pressed and let go without a move, keeps the third (it jumped to the
/// first before).
#[test]
fn a_release_that_did_not_move_keeps_the_choice_at_the_open() {
    let mut side = on_the_third_page();
    let output = side.fixture.output_id();
    let choice = |side: &Side| {
        (side.fixture.state().open_declared(output))
            .expect("open")
            .choice()
    };
    assert_eq!(choice(&side), 2, "opened on group 3");
    side.step(&Step::Button(BTN_LEFT, true));
    side.step(&Step::Button(BTN_LEFT, false));
    assert_eq!(choice(&side), 2, "kept");
    side.step(&Step::Button(BTN_LEFT, true));
    side.step(&Step::Pointer(740.0, 400.0));
    side.step(&Step::Button(BTN_LEFT, false));
    assert_eq!(choice(&side), 3, "a page on");
}

/// J-6796: a declared key entry with no `config_action` opens nothing (kokeWM opens modes by
/// config.toml's `[bindings]` names, the chain's rule), and kokeWM warns of it once a
/// revision (a hot reload of the same body warns no more).
#[test]
fn a_declared_key_with_no_config_action_opens_nothing_and_is_warned_of() {
    let world = world(&[(1, 0, 0), (2, 1, 0)], 1);
    let inert = || {
        mode(
            OverviewSource::GroupGrid,
            OverviewEntry {
                kind: OverviewOpener::Key("Super+E".into()),
                flags: BindingFlags::default(),
                config_action: None,
            },
        )
    };
    let (mut side, log) = capture(|| side(&world, vec![inert()]));
    let warned = |log: &crate::testkit::log_capture::CapturedLog| {
        (log.at_or_above(tracing::Level::WARN).into_iter())
            .filter(|e| e.message.contains("names no config action"))
            .count()
    };
    assert_eq!(warned(&log), 1, "warned of once");
    super_e(&mut side);
    assert!(
        !matches!(
            side.fixture.state().overview_shown(),
            Some((Mode::Declared(_), _))
        ),
        "no declared mode opened"
    );
    let ((), again) = capture(|| side.send(batch(vec![inert()])));
    assert_eq!(warned(&again), 0, "the same revision");
}

/// J-6853: an output change that a mode of the windows in place goes on through (its scene
/// places no miniature nor face: CX2-9) leaves nothing hit until the next frame: the frame
/// drawn before is of the output before (its scale, its size), so hover chooses nothing
/// there until the mode is drawn again.
#[test]
fn after_an_output_change_nothing_is_hit_until_the_next_frame() {
    let world = World {
        windows: vec![
            WindowSpec {
                name: "a",
                rect: (100.0, 100.0, 300.0, 200.0),
                group: Some(1),
                shown: Visibility::Shown,
            },
            WindowSpec {
                name: "b",
                rect: (500.0, 300.0, 300.0, 200.0),
                group: Some(1),
                shown: Visibility::Shown,
            },
        ],
        ..world(&[(1, 0, 0)], 1)
    };
    let mut in_place = mode(OverviewSource::ShownOutputWindows, expo_entry());
    let body = in_place.body.as_mut().expect("a body");
    body.nodes[0].view = OverviewView::WindowsInPlace;
    body.pointer_chooses = true;
    let mut side = side(&world, vec![in_place]);
    super_e(&mut side);
    let output = side.fixture.output_id();
    assert_eq!(
        side.fixture.state().overview_shown(),
        Some((Mode::Declared(1), output))
    );
    side.step(&Step::At(0));
    let at = koke_geom::Point::new(640.0, 400.0);
    assert!(side.fixture.state().declared_hovered(at).is_some(), "drawn");
    let frame = side
        .fixture
        .state()
        .output_frame(output)
        .expect("the output");
    let scaled = koke_geom::OutputFrame::new(
        frame.origin(),
        frame.mode_size(),
        koke_geom::Scale120::from_wire(180).expect("a scale"),
        frame.transform(),
    )
    .expect("a frame");
    side.fixture.change_output(scaled);
    assert_eq!(
        side.fixture.state().overview_shown(),
        Some((Mode::Declared(1), output)),
        "the windows in place go on"
    );
    assert!(
        side.fixture.state().declared_hovered(at).is_none(),
        "the frame of the output before is not hit"
    );
    side.step(&Step::At(16));
    assert!(
        side.fixture.state().declared_hovered(at).is_some(),
        "drawn again"
    );
}

/// O4 stage 2 (GRID): six windows of 600x400 in one group on a 1920x1080 output.
fn six_windows() -> World {
    let names = ["w0", "w1", "w2", "w3", "w4", "w5"];
    World {
        outputs: vec![OutputSpec {
            mode: (1920, 1080),
            scale: 120,
        }],
        groups: vec![GroupSpec {
            id: 1,
            cell: Some((0, 0)),
            output: None,
        }],
        windows: (names.iter().enumerate())
            .map(|(i, &name)| WindowSpec {
                name,
                rect: (40.0 + 30.0 * i as f64, 30.0, 600.0, 400.0),
                group: Some(1),
                shown: Visibility::Shown,
            })
            .collect(),
        shown: vec![(0, 1)],
        config: None,
    }
}

/// A side of `world` with the default package's modes, the clock pinned at the start; the
/// pin and the start.
fn pinned_defaults(world: &World) -> (Side, crate::app::clock::pinned::Pin, koke_time::MonoTime) {
    let start = MonotonicClock.now();
    let pin = crate::app::clock::pinned::Pin::at(start);
    let side = Side::new(
        world,
        batch(crate::app::overview::modes::sample::default_modes()),
        start,
    );
    (side, pin, start)
}

/// `side`'s steps, the pinned clock moved to each `At`.
fn take(
    side: &mut Side,
    pin: &crate::app::clock::pinned::Pin,
    start: koke_time::MonoTime,
    steps: &[Step],
) {
    for step in steps {
        if let Step::At(ms) = step {
            pin.set(crate::app::overview::parity::world::after(start, *ms));
        }
        side.step(step);
    }
}

/// The open mode's choice and CHOICE_MOTION at `t`.
fn choice_and_motion(side: &Side, t: koke_time::MonoTime) -> (usize, f64) {
    let output = side.fixture.output_id();
    let open = side.fixture.state().open_declared(output).expect("open");
    (open.choice(), open.state_at(t).choice_motion)
}

/// O4 stage 2 (GRID): the opening binding's key acts at the open, and where it moves the
/// choice is where the mode opens: the default package's switcher opened by Alt+Tab is on the
/// window next to the focused one at once, CHOICE_MOTION there too (today's `Row::open` on the
/// round's step), not sliding to it.
#[test]
fn the_opening_key_s_move_is_where_the_mode_opens() {
    use crate::testkit::input_codes::{KEY_LEFTALT, KEY_TAB};
    let (mut side, pin, start) = pinned_defaults(&six_windows());
    take(
        &mut side,
        &pin,
        start,
        &[
            Step::Key(KEY_LEFTALT, true),
            Step::Key(KEY_TAB, true),
            Step::Key(KEY_TAB, false),
        ],
    );
    let (choice, motion) = choice_and_motion(&side, start);
    assert!(choice > 0, "a step on from the focused window");
    assert_eq!(motion, choice as f64, "opened there");
}

/// O4 stage 2 (GRID): a window source's CHOICE_MOTION closes up as today's switcher row does
/// (`Row::close_up`, J-1261) when windows go: back at once by those at or before the chosen
/// one, its velocity kept, and on to the choice over the open animation from there. The default
/// package's switcher, Alt+Tab and two Tabs, the chosen window going: the next one takes its
/// place, and CHOICE_MOTION reads one less before it slides back over 500 ms.
#[test]
fn a_window_source_s_choice_motion_closes_up_as_today_s_switcher_row() {
    use crate::testkit::input_codes::{KEY_LEFTALT, KEY_TAB};
    let (mut side, pin, start) = pinned_defaults(&six_windows());
    let at = |ms| crate::app::overview::parity::world::after(start, ms);
    take(
        &mut side,
        &pin,
        start,
        &[
            Step::Key(KEY_LEFTALT, true),
            Step::Key(KEY_TAB, true),
            Step::Key(KEY_TAB, false),
            Step::At(600),
            Step::Key(KEY_TAB, true),
            Step::Key(KEY_TAB, false),
            Step::Key(KEY_TAB, true),
            Step::Key(KEY_TAB, false),
            Step::At(1200),
        ],
    );
    let (c, rest) = choice_and_motion(&side, at(1200));
    assert!(c >= 2, "two Tabs on: {c}");
    assert_eq!(rest, c as f64, "at rest on the choice");
    // The round goes front to back: the last window mapped first.
    let chosen = side.windows[side.windows.len() - 1 - c].0;
    side.step(&Step::Unmap(chosen));
    let (choice, motion) = choice_and_motion(&side, at(1200));
    assert_eq!(choice, c, "the next window takes its place");
    assert!(
        (motion - (c as f64 - 1.0)).abs() < 1e-9,
        "closed up by one: {motion}"
    );
    take(&mut side, &pin, start, &[Step::At(1450)]);
    let (_, mid) = choice_and_motion(&side, at(1450));
    assert!(
        mid > c as f64 - 1.0 && mid < c as f64,
        "sliding back: {mid}"
    );
    take(&mut side, &pin, start, &[Step::At(1700)]);
    assert_eq!(choice_and_motion(&side, at(1700)), (c, c as f64));
}

/// O4 stage 2 (GRID): a window after the chosen one going while the row slides: today's
/// `Row::close_up` (by none) goes on from where the row is and as fast, over a new 500 ms; the
/// row has not come to rest when the slide before would have.
#[test]
fn a_window_after_the_chosen_one_going_starts_the_slide_anew() {
    use crate::testkit::input_codes::{KEY_LEFTALT, KEY_TAB};
    let (mut side, pin, start) = pinned_defaults(&six_windows());
    let at = |ms| crate::app::overview::parity::world::after(start, ms);
    take(
        &mut side,
        &pin,
        start,
        &[
            Step::Key(KEY_LEFTALT, true),
            Step::Key(KEY_TAB, true),
            Step::Key(KEY_TAB, false),
            Step::At(600),
            Step::Key(KEY_TAB, true),
            Step::Key(KEY_TAB, false),
            Step::At(700),
        ],
    );
    let (c, before) = choice_and_motion(&side, at(700));
    assert!(before < c as f64, "sliding: {before}");
    let last = side.windows[0].0;
    side.step(&Step::Unmap(last));
    let (choice, motion) = choice_and_motion(&side, at(700));
    assert_eq!(choice, c);
    assert!(
        (motion - before).abs() < 1e-9,
        "on from where it is: {motion}"
    );
    take(&mut side, &pin, start, &[Step::At(1100)]);
    let (_, later) = choice_and_motion(&side, at(1100));
    assert!(later < c as f64, "a new 500 ms from the going: {later}");
}

/// Every reading `step` past the one before: a CPU clock on which each evaluation is slow.
#[derive(Debug)]
struct Ticking {
    now: std::cell::Cell<std::time::Duration>,
    step: std::time::Duration,
}

impl crate::fx::CpuMeter for Ticking {
    fn taken(&self) -> std::time::Duration {
        let now = self.now.get() + self.step;
        self.now.set(now);
        now
    }
}

/// The default package on two windows a (under (200, 200)) and b (focused), its cube (mode 2)
/// stopped by the CPU watch, with kokeWM's built-ins as `built_ins` says.
fn stopped_default_cube(
    built_ins: crate::app::declared_copy::source::BuiltIns,
) -> (Side, crate::wm::WindowId, crate::wm::WindowId) {
    let world = World {
        windows: vec![
            WindowSpec {
                name: "a",
                rect: (100.0, 100.0, 300.0, 200.0),
                group: Some(1),
                shown: Visibility::Shown,
            },
            WindowSpec {
                name: "b",
                rect: (600.0, 300.0, 300.0, 200.0),
                group: Some(1),
                shown: Visibility::Shown,
            },
        ],
        ..world(&[(1, 0, 0), (2, 1, 0)], 1)
    };
    let mut side = Side::new(
        &world,
        batch(crate::app::overview::modes::sample::default_modes()),
        MonotonicClock.now(),
    );
    side.fixture.state_mut().set_built_ins(built_ins);
    let output = side.fixture.output_id();
    let meter = |step| {
        std::rc::Rc::new(Ticking {
            now: std::cell::Cell::new(std::time::Duration::ZERO),
            step,
        })
    };
    let state = side.fixture.state_mut();
    (state.declared_overviews).set_meter(meter(std::time::Duration::from_millis(1)));
    let open = OpenState {
        open: 1.0,
        ..OpenState::default()
    };
    let _ = state.declared_overview_frame(OverviewModeId(2), output, &open);
    (state.declared_overviews).set_meter(meter(std::time::Duration::ZERO));
    let stopped = (state.overview_modes_status().into_iter())
        .find(|m| m.id == 2)
        .and_then(|m| m.stopped);
    assert_eq!(stopped.as_deref(), Some("cpu"), "the cube stopped");
    let (a, b) = (side.windows[0].1, side.windows[1].1);
    assert_eq!(side.fixture.state().windows().focus(), Some(b));
    (side, a, b)
}

/// Alt+Ctrl held and a left press at (200, 200), over window a.
const CUBE_PRESS: [Step; 4] = [
    Step::Pointer(200.0, 200.0),
    Step::Key(crate::testkit::input_codes::KEY_LEFTALT, true),
    Step::Key(crate::testkit::input_codes::KEY_LEFTCTRL, true),
    Step::Button(BTN_LEFT, true),
];

/// J-7036 (1) (m7-plan 4.8, 4.11): a pointer entry whose mode the CPU watch stopped is as if
/// no mode were bound: on the product path the default package's cube stopped, Alt+Ctrl and a
/// left press on a window is the window's (it takes the focus), not swallowed.
#[test]
fn a_press_on_a_stopped_mode_s_pointer_entry_is_the_window_s() {
    use crate::app::declared_copy::source::BuiltIns;

    let (mut side, a, _) = stopped_default_cube(BuiltIns::Retired);
    for step in &CUBE_PRESS {
        side.step(step);
    }
    assert_eq!(side.fixture.state().overview_shown(), None);
    assert_eq!(
        side.fixture.state().windows().focus(),
        Some(a),
        "the press is the window's"
    );
}

/// CP-M7-4 verify (J-7036 (1)): once the CPU watch is reset (`kokectl effects reset`), the
/// same press opens the declared cube again; while kokeWM's built-ins stand in, a press on
/// the stopped cube's entry opens today's cube, as with no mode bound.
#[test]
fn a_stopped_cube_s_press_after_a_reset_and_with_the_built_ins() {
    use crate::app::declared_copy::source::BuiltIns;

    let (mut side, _, _) = stopped_default_cube(BuiltIns::Retired);
    let output = side.fixture.output_id();
    for step in &CUBE_PRESS {
        side.step(step);
    }
    side.step(&Step::Button(BTN_LEFT, false));
    side.fixture.state_mut().reset_cpu_watch();
    side.step(&Step::Button(BTN_LEFT, true));
    assert_eq!(
        side.fixture.state().overview_shown(),
        Some((Mode::Declared(2), output)),
        "after the reset"
    );

    let (mut side, _, _) = stopped_default_cube(BuiltIns::StandIn);
    for step in &CUBE_PRESS {
        side.step(step);
    }
    assert_eq!(
        side.fixture.state().overview_shown(),
        Some((Mode::Cube, output)),
        "today's cube"
    );
}

/// One 1280x800 output, twelve groups on a 4x3 grid, each holding a window of its own (the
/// expo's twelve items), group 1 shown.
fn twelve_groups() -> World {
    const NAMES: [&str; 12] = [
        "g1", "g2", "g3", "g4", "g5", "g6", "g7", "g8", "g9", "g10", "g11", "g12",
    ];
    World {
        groups: (1..=12)
            .map(|id| GroupSpec {
                id,
                cell: Some(((id - 1) % 4, (id - 1) / 4)),
                output: None,
            })
            .collect(),
        windows: (NAMES.iter().zip(1..))
            .map(|(&name, group)| WindowSpec {
                name,
                rect: (100.0, 100.0, 300.0, 200.0),
                group: Some(group),
                shown: Visibility::Shown,
            })
            .collect(),
        ..world(&[], 1)
    }
}

/// kokectl's answer to `request` (`effects status` or `effects reset`) for `side`'s state.
fn ask(side: &mut Side, request: koke_ipc::Request) -> koke_ipc::reply::Effects {
    use crate::app::deferred::AppData;
    use crate::app::ipc::{IpcTarget, answer};
    use crate::app::output_change::{OutputChange, OutputChangeError, PowerChange};
    use crate::app::services::RestartError;
    use crate::app::supervisor::{ServiceId, SupervisorError};
    use koke_ipc::{Response, reply};

    struct Asks<'a>(&'a mut crate::app::State);
    impl AppData for Asks<'_> {
        fn state_mut(&mut self) -> &mut crate::app::State {
            self.0
        }
    }
    impl IpcTarget for Asks<'_> {
        fn change_output(&mut self, _: &OutputChange) -> Result<(), OutputChangeError> {
            Err(OutputChangeError::Unsupported)
        }
        fn power_outputs(&mut self, _: &PowerChange) -> Result<(), OutputChangeError> {
            Err(OutputChangeError::Unsupported)
        }
        fn restart_service(&mut self, svc: ServiceId) -> Result<(), RestartError> {
            Err(SupervisorError::Unknown(svc).into())
        }
    }
    match answer(&mut Asks(side.fixture.state_mut()), request) {
        Response::Ok(value) => reply::decode(value).expect("the effects' reply"),
        other => panic!("{other:?}"),
    }
}

/// m7-plan 4.11's CPU watch L2 for the overview (J-5554, ADR-027 decision 9): the default
/// package's expo open over twelve items on the product path (kokeWM's built-ins retired),
/// its frame program made slow (20 µs a unit, past the 18.75 µs line: the meter's), is ended
/// for the budget within the watch's window ([`End::CpuBudget`]: the mode closes at once and
/// the windows are drawn as they are), warned of once; `kokectl effects status` tells it
/// stopped, and Super+E opens nothing while it is; `kokectl effects reset`, and again a reload
/// of the configuration, open it again.
///
/// [`End::CpuBudget`]: crate::app::overview::machine::End::CpuBudget
#[test]
fn an_open_expo_ended_for_the_cpu_budget_comes_back_after_a_reset_or_a_reload() {
    use crate::app::declared_copy::source::BuiltIns;
    use crate::config::{CONFIG_FILE, ModContext};
    use koke_ipc::Request;

    const WARNED: &str = "a declared overview mode took more than the overview's share of the \
                          main loop: it does not open again this session (`kokectl effects \
                          reset` or a config reload brings it back)";
    let meter = |us| {
        std::rc::Rc::new(Ticking {
            now: std::cell::Cell::new(std::time::Duration::ZERO),
            step: std::time::Duration::from_micros(us),
        })
    };
    let (mut side, pin, start) = pinned_defaults(&twelve_groups());
    side.fixture.state_mut().set_built_ins(BuiltIns::Retired);
    let output = side.fixture.output_id();
    let a = side.windows[0].1;
    let mut ms = 0;
    let super_e_and_wait = |side: &mut Side, ms: &mut u64| {
        take(side, &pin, start, &[Step::At(*ms)]);
        super_e(side);
        *ms += 600;
        take(side, &pin, start, &[Step::At(*ms)]);
    };

    super_e_and_wait(&mut side, &mut ms);
    assert_eq!(
        side.fixture.state().overview_shown(),
        Some((Mode::Declared(1), output)),
        "the expo opens"
    );
    let items = (side.fixture.state().open_declared(output))
        .and_then(|open| open.frame.as_ref())
        .map(|frame| frame.items.len());
    assert_eq!(items, Some(12), "over twelve items");

    side.fixture
        .state_mut()
        .declared_overviews
        .set_meter(meter(20));
    let mut ended_at = None;
    let ((), log) = capture(|| {
        for f in 1..=60 {
            ms += 16;
            take(&mut side, &pin, start, &[Step::At(ms)]);
            if side.fixture.state().overview_shown().is_none() {
                ended_at = Some(f);
                break;
            }
        }
    });
    let ended_at = ended_at.expect("the watch ends the open mode");
    assert!(ended_at <= 30, "within the watch's window: {ended_at}");
    assert_eq!(log.lines(WARNED).len(), 1, "warned once: {log:?}");
    assert!(
        !side.fixture.state().mode_owns_keyboard(),
        "the input is back"
    );
    let now = side.now();
    let scene = side.fixture.state_mut().scene_at(output, now);
    let window = side
        .fixture
        .state()
        .windows()
        .get(a)
        .expect("a")
        .window()
        .clone();
    assert!(
        scene.windows.iter().any(|w| w.window == window),
        "the shown group's window is drawn as it is"
    );
    let told = ask(&mut side, Request::EffectsStatus);
    let expo = told.overviews.iter().find(|m| m.id == 1).expect("the expo");
    assert_eq!(expo.stopped.as_deref(), Some("cpu"));
    let stop = (told.stopped.iter())
        .find(|s| s.kind == "overview")
        .expect("kokectl tells the stop");
    assert_eq!((stop.id, stop.reason.as_str()), (1, "cpu"));

    side.fixture
        .state_mut()
        .declared_overviews
        .set_meter(meter(0));
    super_e_and_wait(&mut side, &mut ms);
    assert_eq!(
        side.fixture.state().overview_shown(),
        None,
        "stopped: Super+E opens nothing"
    );

    let reset = ask(&mut side, Request::EffectsReset { effect: None });
    let expo = reset
        .overviews
        .iter()
        .find(|m| m.id == 1)
        .expect("the expo");
    assert_eq!(expo.stopped, None);
    super_e_and_wait(&mut side, &mut ms);
    assert_eq!(
        side.fixture.state().overview_shown(),
        Some((Mode::Declared(1), output)),
        "the expo opens again after the reset"
    );

    // Ended again, a reload of the configuration brings it back too.
    side.fixture
        .state_mut()
        .declared_overviews
        .set_meter(meter(20));
    for _ in 0..60 {
        ms += 16;
        take(&mut side, &pin, start, &[Step::At(ms)]);
    }
    assert_eq!(side.fixture.state().overview_shown(), None, "ended again");
    let told = ask(&mut side, Request::EffectsStatus);
    let expo = told.overviews.iter().find(|m| m.id == 1).expect("the expo");
    assert_eq!(expo.stopped.as_deref(), Some("cpu"), "stopped again");
    side.fixture
        .state_mut()
        .declared_overviews
        .set_meter(meter(0));
    let dir = tempfile::tempdir().expect("a directory");
    std::fs::write(dir.path().join(CONFIG_FILE), "").expect("written");
    let state = side.fixture.state_mut();
    state.start_config(Some(dir.path().to_owned()), ModContext::Tty);
    state.reload_config().expect("a good configuration");
    super_e_and_wait(&mut side, &mut ms);
    assert_eq!(
        side.fixture.state().overview_shown(),
        Some((Mode::Declared(1), output)),
        "the expo opens again after the reload"
    );
}
