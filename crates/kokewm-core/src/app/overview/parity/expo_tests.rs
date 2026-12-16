// SPDX-License-Identifier: GPL-3.0-or-later
//! O4 stage 2 (GRID): the default package's expo (`overview-default`, the C# `Expo`) against
//! today's Rust expo through the parity tool (m7-plan 7's O row: maps 1e-6, tints 1e-9; parts,
//! order, hits, phases and questions equal), over the O4 row's scenarios: the open and the
//! close at the product's frame cadence, the keys (the arrows to every edge and corner, two
//! presses for a diagonal, Return, KP_Enter, space, Escape, 1–9), fast hover runs (CX2-8's
//! moving value), clicks on a window in a tile and on a tile's empty space, a window going
//! while it is open, a refusal and the return from it, output scales 1, 1.25, 1.5 and 2, 1–9
//! groups and grids with holes (J-6687), 0–24 windows, minimized and hidden windows, and
//! config.toml's values the expo reads (`[bindings]`'s `mod` and the `expo` key).
//!
//! What the stage-4 contract cannot say is a known class with its measured size
//! ([`super::scenario::Known`]); any other row fails.

use super::diff::{GATE, Report, Row};
use super::run;
use super::scenario::{Known, Script, check, is_map, is_tint};
use super::world::{GroupSpec, Step, Visibility, WindowSpec, World};
use crate::app::overview::modes::sample;
use crate::testkit::fixture::OutputSpec;
use crate::testkit::input_codes::{
    BTN_LEFT, KEY_DOWN, KEY_E, KEY_ENTER, KEY_ESC, KEY_LEFT, KEY_LEFTALT, KEY_LEFTMETA, KEY_RIGHT,
    KEY_SPACE, KEY_UP,
};

/// evdev's codes the shared table does not name.
const KEY_1: u32 = 2;
const KEY_3: u32 = 4;
const KEY_9: u32 = 10;
const KEY_W: u32 = 17;
const KEY_KPENTER: u32 = 96;

/// The world's window names.
pub(super) const NAMES: [&str; 24] = [
    "w0", "w1", "w2", "w3", "w4", "w5", "w6", "w7", "w8", "w9", "w10", "w11", "w12", "w13", "w14",
    "w15", "w16", "w17", "w18", "w19", "w20", "w21", "w22", "w23",
];

/// The output's logical size at `scale` (× 120) of a 1920x1080 mode.
pub(super) fn logical(scale: u32) -> (f64, f64) {
    let k = f64::from(scale) / 120.0;
    (1920.0 / k, 1080.0 / k)
}

/// A world of one 1920x1080 output at `scale`, the groups `cells` (id, (column, row)), the
/// first shown, and `windows` windows over the groups in turn (window `i` in group
/// `cells[i % n]`), each placed apart; `minimized` and `hidden` name window indices so shown.
fn grid_world(
    scale: u32,
    cells: &[(u32, (u32, u32))],
    windows: usize,
    minimized: &[usize],
    hidden: &[usize],
) -> World {
    let (w, h) = logical(scale);
    let windows = (0..windows)
        .map(|i| {
            let shown = if minimized.contains(&i) {
                Visibility::Minimized
            } else if hidden.contains(&i) {
                Visibility::Hidden
            } else {
                Visibility::Shown
            };
            let k = i as f64;
            WindowSpec {
                name: NAMES[i],
                rect: (
                    (40.0 + 37.0 * k).min(w - 300.0).round(),
                    (30.0 + 23.0 * k).min(h - 200.0).round(),
                    (w * 0.4 + 11.0 * k).round(),
                    (h * 0.35 + 7.0 * k).round(),
                ),
                group: Some(cells[i % cells.len()].0),
                shown,
            }
        })
        .collect();
    World {
        outputs: vec![OutputSpec {
            mode: (1920, 1080),
            scale,
        }],
        groups: (cells.iter())
            .map(|&(id, cell)| GroupSpec {
                id,
                cell: Some(cell),
                output: None,
            })
            .collect(),
        windows,
        shown: vec![(0, cells[0].0)],
        config: None,
    }
}

/// `n` groups (1–9) on a grid of 3 columns, row by row (a last row short of 3 has holes).
fn groups(n: u32) -> Vec<(u32, (u32, u32))> {
    (1..=n)
        .map(|id| (id, ((id - 1) % 3, (id - 1) / 3)))
        .collect()
}

/// Points over the output to probe: a 5×4 lattice inside it.
fn lattice(scale: u32) -> Vec<(f64, f64)> {
    let (w, h) = logical(scale);
    (0..4)
        .flat_map(|r| {
            (0..5).map(move |c| {
                (
                    w * (0.1 + 0.2 * f64::from(c)),
                    h * (0.12 + 0.25 * f64::from(r)),
                )
            })
        })
        .collect()
}

/// The default package's four modes, as a host of the fourth stage declares them.
fn report_of(world: &World, script: &[Step]) -> Report {
    run(world, script, sample::default_modes(), GATE)
}

/// Mod+E (the fixture's Mod is Super).
fn mod_e(s: &mut Script) -> &mut Script {
    s.then([Step::Key(KEY_LEFTMETA, true)])
        .press(KEY_E)
        .then([Step::Key(KEY_LEFTMETA, false)])
}

/// The opening, sampled on its way; the expo opened at `t` and sampled at rest at `t + 400`.
fn opened(s: &mut Script, probes: &[(f64, f64)]) {
    let t = s.now();
    mod_e(s)
        .sample("open 0", probes)
        .until(t + 48)
        .sample("open 48", &[])
        .until(t + 160)
        .sample("open 160", &[])
        .until(t + 400)
        .sample("open", probes);
}

/// The closing after a choice or a cancel at the time now: sampled on its way and when it is
/// gone (each sample named `close:<name> <ms>`).
fn closing(s: &mut Script, name: &str) {
    let t = s.now();
    s.sample(&format!("close:{name} 0"), &[])
        .then([Step::Answer(true)])
        .until(t + 16)
        .sample(&format!("close:{name} 16"), &[])
        .until(t + 160)
        .sample(&format!("close:{name} 160"), &[])
        .until(t + 288)
        .sample(&format!("close:{name} 288"), &[])
        .until(t + 400)
        .sample(&format!("close:{name} gone"), &[]);
}

/// Open; the arrows to the grid's right and bottom edges and past them, back by two presses
/// (a diagonal step); Return at rest; the closing into the tile chosen.
fn keys_script(scale: u32) -> Vec<Step> {
    let probes = lattice(scale);
    let (w, h) = logical(scale);
    let mut s = Script::new();
    s.then([Step::Pointer(w / 2.0, h / 2.0)]);
    opened(&mut s, &probes);
    s.press(KEY_RIGHT)
        .until(448)
        .sample("right 48", &[])
        .until(700)
        .press(KEY_DOWN)
        .until(800)
        .sample("down 100", &[])
        .until(1000)
        .press(KEY_DOWN)
        .press(KEY_DOWN)
        .press(KEY_RIGHT)
        .press(KEY_RIGHT)
        .until(1300)
        .sample("corner", &probes)
        .press(KEY_LEFT)
        .press(KEY_UP)
        .until(1600)
        .sample("diagonal", &[])
        .press(KEY_ENTER);
    closing(&mut s, "chose");
    s.done()
}

/// Rows of the hover at a probe over a grid's hole: today's expo chooses the empty tile,
/// the declared one keeps its choice (J-6928, the user's).
fn hole_hover(row: &Row) -> bool {
    row.field == "hover" && row.rust.starts_with("empty cell") && row.declared == "-"
}

const HOLES: Known = Known {
    class: "J-6928 hover over a hole",
    rows: hole_hover,
    bound: None,
};

/// E1 (DEF's record, J-6873, J-6896): the focus heads for the tile chosen from the closing's
/// first frame after its first (its target is held while OPEN is 1, which it still is in the
/// frame at the choice's time), so the zoom into it lags today's by a frame.
fn closing_lag(row: &Row) -> bool {
    row.step.starts_with("close:") && is_map(row)
}

const CLOSING_LAG: Known = Known {
    class: "E1 the closing's focus a frame late",
    rows: closing_lag,
    bound: Some(CLOSING_LAG_BOUND),
};

/// E1's largest map delta (physical px of a 1920x1080 output), measured: 175 at the frame
/// 16 ms after the choice of a tile two columns away (84 one column away; 7 at 288 ms). It
/// grows with the distance between the tile shown and the one chosen.
const CLOSING_LAG_BOUND: f64 = 180.0;

/// E7 (GRID): a cancel (Escape, the opening binding again) turns the declared choice back to
/// the tile shown, whose light heads for 1 over 200 ms while it zooms in, the tile chosen
/// before dimming; today's `cancel_overview` leaves the lights as they were.
fn cancel_lights(row: &Row) -> bool {
    row.step.starts_with("close:") && is_tint(row)
}

const CANCEL_LIGHTS: Known = Known {
    class: "E7 a cancel lights the tile shown again",
    rows: cancel_lights,
    bound: Some(0.3 + 1e-6),
};

/// The open, the arrows, a diagonal by two presses and Return close as today's expo does, at
/// output scales 1, 1.25, 1.5 and 2, with a minimized and a hidden window.
#[test]
fn the_expo_opens_steps_and_closes_as_today_at_each_scale() {
    for scale in [120, 150, 180, 240] {
        let world = grid_world(scale, &groups(9), 12, &[3], &[5]);
        let report = report_of(&world, &keys_script(scale));
        check(&format!("keys at {scale}"), &report, &[CLOSING_LAG]);
    }
}

/// Return, KP_Enter and space show the group chosen as today's expo does.
#[test]
fn return_kp_enter_and_space_show_the_group_chosen() {
    let world = grid_world(120, &groups(9), 9, &[], &[]);
    for (name, code) in [
        ("Return", KEY_ENTER),
        ("KP_Enter", KEY_KPENTER),
        ("space", KEY_SPACE),
    ] {
        let mut s = Script::new();
        mod_e(&mut s)
            .until(400)
            .press(KEY_RIGHT)
            .until(700)
            .press(code);
        closing(&mut s, "key");
        check(name, &report_of(&world, &s.done()), &[CLOSING_LAG]);
    }
}

/// AU-1: the arrows and Return act while the opening binding's Super is still held, as today's
/// expo matches its keys whatever the modifiers.
#[test]
fn the_keys_act_while_super_is_still_held() {
    let world = grid_world(120, &groups(9), 9, &[], &[]);
    let mut s = Script::new();
    s.then([Step::Key(KEY_LEFTMETA, true)])
        .press(KEY_E)
        .until(400)
        .press(KEY_RIGHT)
        .press(KEY_DOWN)
        .until(700)
        .sample("held keys", &[])
        .press(KEY_ENTER);
    closing(&mut s, "held");
    s.then([Step::Key(KEY_LEFTMETA, false)]);
    check(
        "keys with Super held",
        &report_of(&world, &s.done()),
        &[CLOSING_LAG],
    );
}

/// Escape after the choice moved closes into the tile shown as today's expo (the zoom and the
/// focus); its lights are E7's.
#[test]
fn escape_closes_into_the_tile_shown() {
    let world = grid_world(120, &groups(9), 9, &[], &[]);
    let mut s = Script::new();
    mod_e(&mut s)
        .until(400)
        .press(KEY_RIGHT)
        .press(KEY_DOWN)
        .until(700)
        .press(KEY_ESC);
    closing(&mut s, "escape");
    let report = report_of(&world, &s.done());
    let tallies = check("escape", &report, &[CANCEL_LIGHTS]);
    assert!(
        tallies[0].rows > 0,
        "the recorded difference shows: {report}"
    );
    assert!(
        report.rows.iter().all(|r| !is_map(r)),
        "it zooms into the tile shown as today's: {report}"
    );
}

/// E4 (DEF's record; the contract gives a key one action): 1–9 move the choice to the n-th
/// cell and Return shows it; today's expo shows it at once. Every row is of the steps after
/// the number, and the declared side then shows the same group with Return.
#[test]
fn numbers_move_the_choice_and_return_shows_it() {
    fn after_number(row: &Row) -> bool {
        row.step.starts_with("number")
    }
    let world = grid_world(120, &groups(9), 9, &[], &[]);
    for (n, code) in [(1, KEY_1), (3, KEY_3), (9, KEY_9)] {
        let mut s = Script::new();
        mod_e(&mut s)
            .until(400)
            .press(KEY_RIGHT)
            .until(700)
            .press(code)
            .sample("number 0", &[])
            .then([Step::Answer(true)])
            .until(1100)
            .sample("number rest", &[]);
        let report = report_of(&world, &s.done());
        let tallies = check(
            &format!("number {n}"),
            &report,
            &[Known {
                class: "E4 a number shows at once today",
                rows: after_number,
                bound: None,
            }],
        );
        assert!(tallies[0].rows > 0, "the difference is real: {report}");
        let asked = report.rows_of("number 0", "asked");
        assert_eq!(asked.len(), 1, "{report}");
        assert_eq!(asked[0].rust, format!("group {n} on output 0 (Expo)"));
        assert_eq!(asked[0].declared, "");
    }
}

/// After a number, Return: the declared expo asks for the n-th cell's group as today's did
/// with the number alone.
#[test]
fn a_number_then_return_asks_what_today_s_number_asked() {
    let world = grid_world(120, &groups(9), 9, &[], &[]);
    let script = |declared: bool| {
        let mut s = Script::new();
        mod_e(&mut s).until(400).press(KEY_3);
        if declared {
            s.press(KEY_ENTER);
        }
        s.sample("asked", &[]);
        s.done()
    };
    let rust = report_of(&world, &script(false));
    let declared = report_of(&world, &script(true));
    let asked = |r: &Report, rust: bool| {
        r.rows_of("asked", "asked")
            .first()
            .map(|row| {
                if rust {
                    row.rust.clone()
                } else {
                    row.declared.clone()
                }
            })
            .unwrap_or_default()
    };
    // With the number alone, today's asks; with Return after it, the declared one asks the same.
    assert_eq!(asked(&rust, true), "group 3 on output 0 (Expo)", "{rust}");
    assert!(
        declared.rows_of("asked", "asked").is_empty(),
        "both ask the same: {declared}"
    );
}

/// A fast hover run (a tile each frame, CX2-8's moving value: the lights turn back mid-way),
/// a click on a window in a tile that the policy refuses (the expo closes into the tile shown,
/// its closing again from where it is, as today's) and the return (it opens again), then a
/// click on a tile's empty space (its group).
#[test]
fn hover_runs_clicks_and_a_refusal_as_today() {
    let scale = 120;
    let world = grid_world(scale, &groups(6), 12, &[], &[]);
    let probes = lattice(scale);
    let (w, h) = logical(scale);
    let mut s = Script::new();
    s.then([Step::Pointer(w / 2.0, h / 2.0)]);
    opened(&mut s, &probes);
    let run = [
        (0.2, 0.3),
        (0.5, 0.3),
        (0.8, 0.3),
        (0.5, 0.3),
        (0.2, 0.7),
        (0.5, 0.7),
    ];
    for (i, (x, y)) in run.iter().enumerate() {
        s.then([Step::Pointer(w * x, h * y)])
            .until(416 + 16 * i as u64)
            .sample(&format!("run {i}"), &[]);
    }
    s.until(560)
        .sample("run settles", &[])
        .until(800)
        .sample("run rests", &probes)
        .then([
            Step::Pointer(w * 0.2, h * 0.32),
            Step::Button(BTN_LEFT, true),
            Step::Button(BTN_LEFT, false),
        ])
        .sample("click", &[])
        .until(816)
        .then([Step::Answer(false)])
        .sample("refused 0", &[])
        .until(900)
        .sample("refused 84", &[])
        .until(1200)
        .sample("refused gone", &probes)
        .until(1300);
    opened(&mut s, &probes);
    s.then([
        Step::Pointer(w * 0.82, h * 0.62),
        Step::Button(BTN_LEFT, true),
        Step::Button(BTN_LEFT, false),
    ]);
    closing(&mut s, "empty click");
    check(
        "hover, clicks and a refusal",
        &report_of(&world, &s.done()),
        &[CLOSING_LAG],
    );
}

/// The pointer moving to another tile while the expo opens (E2: the choice moves; today's
/// zoom stays on the tile shown).
#[test]
fn hover_while_it_opens() {
    fn opening(row: &Row) -> bool {
        row.step.starts_with("opening") && is_map(row)
    }
    let scale = 120;
    let world = grid_world(scale, &groups(9), 9, &[], &[]);
    let (w, h) = logical(scale);
    let mut s = Script::new();
    s.then([Step::Pointer(w / 2.0, h / 2.0)]);
    mod_e(&mut s)
        .until(32)
        .then([Step::Pointer(w * 0.85, h * 0.85)])
        .sample("opening 32", &[])
        .until(96)
        .sample("opening 96", &[])
        .until(208)
        .sample("opening 208", &[])
        .until(400)
        .sample("open", &lattice(scale))
        .press(KEY_ENTER);
    closing(&mut s, "chose");
    check(
        "hover while it opens",
        &report_of(&world, &s.done()),
        &[
            Known {
                class: "E2 the choice moving while it opens draws the zoom off the tile shown",
                rows: opening,
                bound: Some(OPENING_BOUND),
            },
            CLOSING_LAG,
        ],
    );
}

/// E2's largest map delta (physical px of a 1920x1080 output), measured: 126 at 96 ms, the
/// pointer having moved two tiles over at 32 ms.
const OPENING_BOUND: f64 = 130.0;

/// 1–9 groups: full rows step and close as today's expo; a short last row's holes only answer
/// the hover as J-6928 records.
#[test]
fn one_to_nine_groups_as_today() {
    let scale = 120;
    for n in 1..=9 {
        let world = grid_world(scale, &groups(n), 2 * n as usize, &[0], &[1]);
        let probes = lattice(scale);
        let mut s = Script::new();
        opened(&mut s, &probes);
        // Along the first row only: a short last row's holes are J-6928's.
        s.press(KEY_RIGHT)
            .until(500)
            .sample("right", &probes)
            .press(KEY_RIGHT)
            .press(KEY_RIGHT)
            .until(800)
            .sample("edge", &[])
            .press(KEY_ENTER);
        closing(&mut s, "chose");
        check(
            &format!("{n} groups"),
            &report_of(&world, &s.done()),
            &[HOLES, CLOSING_LAG],
        );
    }
}

/// J-6687 and J-6928 on a grid with holes (cells (0,0), (2,0), (1,1), (0,2)): the tiles where
/// today's expo draws them; the arrows step over a hole to the next group (today: they stop
/// on the empty tile, every tile dim, and step on at the next press), the hover over a hole
/// keeps the choice. The rows are those two, and a step that does not meet a hole is the same.
#[test]
fn a_grid_with_holes_draws_its_tiles_where_today_s_does() {
    fn hole_step(row: &Row) -> bool {
        row.step.starts_with("hole") && (is_tint(row) || is_map(row))
    }
    let scale = 120;
    let holes = [(1, (0, 0)), (2, (2, 0)), (3, (1, 1)), (4, (0, 2))];
    let world = grid_world(scale, &holes, 8, &[], &[]);
    let probes = lattice(scale);
    let mut s = Script::new();
    opened(&mut s, &probes);
    // Down from (0, 0) is a hole today steps onto, then (0, 2).
    s.press(KEY_DOWN)
        .until(700)
        .sample("hole down", &probes)
        .press(KEY_DOWN)
        .until(1000)
        .sample("hole down twice", &[])
        .press(KEY_ENTER);
    closing(&mut s, "chose");
    let report = report_of(&world, &s.done());
    let tallies = check(
        "holes",
        &report,
        &[
            HOLES,
            Known {
                class: "J-6928 an arrow over a hole",
                rows: hole_step,
                bound: None,
            },
            CLOSING_LAG,
        ],
    );
    assert!(
        tallies[1].rows > 0,
        "the recorded difference shows: {report}"
    );
    assert!(
        (report.rows.iter()).all(|r| !(r.step.starts_with("open") && is_map(r))),
        "the tiles of a grid with holes are where today's are: {report}"
    );
}

/// 0, 1 and 24 windows on the output (minimized and hidden among them).
#[test]
fn zero_to_twenty_four_windows() {
    let scale = 120;
    for windows in [0, 1, 24] {
        let world = grid_world(scale, &groups(6), windows, &[0, 7], &[1, 8]);
        check(
            &format!("{windows} windows"),
            &report_of(&world, &keys_script(scale)),
            &[HOLES, CLOSING_LAG],
        );
    }
}

/// A window of a tile goes while the expo is open (its thumbnail leaves the tile), and the
/// window the user clicks goes while the expo closes into its group.
#[test]
fn a_window_going_while_it_is_open() {
    let scale = 120;
    let world = grid_world(scale, &groups(6), 12, &[], &[]);
    let (w, h) = logical(scale);
    let mut s = Script::new();
    s.then([Step::Pointer(w / 2.0, h / 2.0)]);
    opened(&mut s, &lattice(scale));
    s.then([Step::Unmap("w0")])
        .sample("went", &lattice(scale))
        .until(500)
        .then([
            Step::Pointer(w * 0.5, h * 0.32),
            Step::Button(BTN_LEFT, true),
            Step::Button(BTN_LEFT, false),
            Step::Unmap("w1"),
        ]);
    closing(&mut s, "clicked went");
    check(
        "a window going",
        &report_of(&world, &s.done()),
        &[CLOSING_LAG],
    );
}

/// config.toml's values the expo reads: `[bindings]`'s `mod = "alt"` and its key moved to
/// Mod+W (both modes open with Alt+W, Alt+E opens neither).
#[test]
fn the_expo_key_moved_in_config_toml() {
    let config =
        crate::config::parse("[bindings]\nmod = \"alt\"\n\"Mod+W\" = { action = \"expo\" }\n")
            .expect("a config");
    let scale = 150;
    let mut world = grid_world(scale, &groups(4), 6, &[], &[]);
    world.config = Some(config);
    let probes = lattice(scale);
    let mut s = Script::new();
    s.then([Step::Key(KEY_LEFTALT, true)])
        .press(KEY_W)
        .then([Step::Key(KEY_LEFTALT, false)])
        .sample("open 0", &probes)
        .until(400)
        .sample("open", &probes)
        .press(KEY_RIGHT)
        .until(700)
        .then([Step::Key(KEY_LEFTALT, true)])
        .press(KEY_W)
        .then([Step::Key(KEY_LEFTALT, false)]);
    closing(&mut s, "toggled");
    check(
        "the key moved",
        &report_of(&world, &s.done()),
        &[HOLES, CANCEL_LIGHTS],
    );
}

/// F1 (the verifier's record; J-6883's ratio): on an output whose logical size is not whole
/// (2560x1440 at 1.5, 3840x2160 at 1.75), the declared expo's physical scale is OUTPUT_WIDTH
/// ÷ the whole logical width, today's the output's own: up to 0.48 physical px off on the
/// output, 1.02 off it (a tile far out while it zooms). The contract has no symbol of the
/// output's scale.
#[test]
fn the_expo_on_outputs_of_a_fractional_logical_size() {
    for (mode, scale) in [((2560, 1440), 180), ((3840, 2160), 210)] {
        let mut world = grid_world(scale, &groups(9), 12, &[3], &[5]);
        world.outputs[0].mode = mode;
        let report = report_of(&world, &keys_script(scale));
        let tallies = check(
            &format!("{mode:?} at {scale}"),
            &report,
            &[
                CLOSING_LAG,
                Known {
                    class: "F1 the scale from a whole logical width",
                    rows: is_map,
                    bound: Some(1.05),
                },
            ],
        );
        assert!(
            tallies[1].rows > 0,
            "the recorded difference shows: {report}"
        );
    }
}

/// Two outputs, the pointer on the second: the expo opens there on the group it shows.
#[test]
fn the_expo_on_the_output_under_the_pointer() {
    let mut world = grid_world(120, &groups(6), 6, &[], &[]);
    world.outputs.push(OutputSpec {
        mode: (1920, 1080),
        scale: 120,
    });
    world.shown.push((1, 2));
    for spec in &mut world.windows {
        if spec.group == Some(2) {
            spec.rect.0 += 1920.0;
        }
    }
    let probes: Vec<(f64, f64)> = lattice(120)
        .into_iter()
        .map(|(x, y)| (x + 1920.0, y))
        .collect();
    let mut s = Script::new();
    s.then([Step::Pointer(2500.0, 540.0)]);
    opened(&mut s, &probes);
    s.press(KEY_RIGHT)
        .until(700)
        .sample("right", &probes)
        .press(KEY_ENTER);
    closing(&mut s, "chose");
    check(
        "the second output",
        &report_of(&world, &s.done()),
        &[HOLES, CLOSING_LAG],
    );
}

/// The pointer's other ways in the open expo: a right click on a tile and a wheel do nothing
/// as today's; a left press on one tile (the press chooses and the expo closes) moved over
/// another before it is let go: E8 (the verifier's record), today's expo lights the tile
/// under the pointer while it closes (its zoom stays on the tile chosen), the declared one
/// takes no hover while it closes (O3's rule): 0.3 of brightness on the two tiles until it
/// is gone. Its lights follow CHOICE, which the closing must not move.
#[test]
fn right_clicks_wheels_and_a_press_moved_to_another_tile() {
    fn closing_hover(row: &Row) -> bool {
        row.step.starts_with("close:") && is_tint(row)
    }
    let scale = 120;
    let world = grid_world(scale, &groups(9), 9, &[], &[]);
    let probes = lattice(scale);
    let (w, h) = logical(scale);
    let mut s = Script::new();
    s.then([Step::Pointer(w * 0.18, h * 0.18)]);
    opened(&mut s, &probes);
    s.then([
        Step::Button(crate::testkit::input_codes::BTN_RIGHT, true),
        Step::Button(crate::testkit::input_codes::BTN_RIGHT, false),
    ])
    .sample("right click", &[])
    .then([Step::Wheel {
        value: 15.0,
        v120: 120,
    }])
    .sample("wheel", &[])
    .until(500)
    .then([
        Step::Pointer(w * 0.18, h * 0.18),
        Step::Button(BTN_LEFT, true),
        Step::Pointer(w * 0.82, h * 0.82),
    ])
    .until(516)
    .sample("close:pressed and moved", &[])
    .then([Step::Button(BTN_LEFT, false)]);
    closing(&mut s, "moved press");
    let report = report_of(&world, &s.done());
    let tallies = check(
        "pointer ways",
        &report,
        &[
            CLOSING_LAG,
            Known {
                class: "E8 a hover while it closes lights the tile under the pointer today",
                rows: closing_hover,
                bound: Some(0.3 + 1e-6),
            },
        ],
    );
    assert!(
        tallies[1].largest > 0.29,
        "the recorded difference shows: {report}"
    );
}

/// AU-1's verifier: the expo bound to Mod and one of its own keys (space, Down). Today's expo
/// takes its binding before its keys, so the opening press only opens it and a second press,
/// Super still held, closes it without a choice; the held Super set aside must not make the
/// opening press one of the expo's keys (J-6783) nor the second press a choice.
#[test]
fn the_expo_bound_to_one_of_its_keys_opens_and_closes_with_super_held() {
    for (binding, key) in [("Mod+space", KEY_SPACE), ("Mod+Down", KEY_DOWN)] {
        let config = crate::config::parse(&format!(
            "[bindings]\n\"{binding}\" = {{ action = \"expo\" }}\n"
        ))
        .expect("a config");
        let mut world = grid_world(120, &groups(4), 4, &[], &[]);
        world.config = Some(config);
        let mut s = Script::new();
        s.then([Step::Key(KEY_LEFTMETA, true)])
            .press(key)
            .until(400)
            .press(KEY_RIGHT)
            .until(700)
            .sample("moved", &[])
            .press(key);
        closing(&mut s, "toggled held");
        s.then([Step::Key(KEY_LEFTMETA, false)]);
        check(
            &format!("{binding} toggled with Super held"),
            &report_of(&world, &s.done()),
            &[CLOSING_LAG, CANCEL_LIGHTS],
        );
    }
}

// --- CP-M7-4 (J-6964): a driven value's target at the input's time. ---

/// J-6964: a key that moves the choice between two frames starts the lights' motion at the
/// key's time, as today's expo retargets its lights on the key (`expo.rs`), not at the next
/// frame's target time (the product draws at the next vblank; the parity tool draws at the
/// input's time, J-6924, so it never sees this). The expo of 4 groups at rest; Right at 1000;
/// the next frame for 1016: the newly chosen tile's light has moved off 0.7 by then.
#[test]
fn a_choice_between_frames_moves_its_lights_from_the_key_s_time() {
    use koke_time::Clock as _;
    let start = crate::app::clock::MonotonicClock.now();
    let pin = crate::app::clock::pinned::Pin::at(start);
    let at = |ms| super::world::after(start, ms);
    let world = grid_world(120, &groups(4), 4, &[], &[]);
    let mut batch = vec![koke_policy::contract::Command::ResetDeclarations];
    batch.extend(
        (sample::default_modes().into_iter())
            .map(|m| koke_policy::contract::Command::DeclareOverview(Box::new(m))),
    );
    let mut side = super::world::Side::new(&world, batch, start);
    for step in [
        Step::Key(KEY_LEFTMETA, true),
        Step::Key(KEY_E, true),
        Step::Key(KEY_E, false),
        Step::Key(KEY_LEFTMETA, false),
        Step::At(900),
    ] {
        if let Step::At(ms) = step {
            pin.set(at(ms));
        }
        side.step(&step);
    }
    let output = side.fixture.output_id();
    let choice = |side: &super::world::Side| {
        (side.fixture.state().open_declared(output))
            .expect("the expo is open")
            .choice()
    };
    let before = choice(&side);
    // The key alone, no frame drawn at its time.
    pin.set(at(1000));
    side.fixture.key(KEY_RIGHT, true);
    side.fixture.key(KEY_RIGHT, false);
    let chosen = choice(&side);
    assert_ne!(chosen, before, "Right moved the choice");
    let _ = side.fixture.state_mut().scene_at(output, at(1016));
    let frame = (side.fixture.state().open_declared(output))
        .and_then(|open| open.frame.as_ref())
        .expect("a frame for 1016");
    let light = (frame.draws().iter())
        .find(|node| node.item.is_some_and(|(index, _)| index == chosen))
        .expect("the chosen tile")
        .tint
        .brightness;
    assert!(
        light > 0.7 + 1e-3,
        "16 ms into the light's motion from the key: {light}"
    );
}
