// SPDX-License-Identifier: GPL-3.0-or-later
//! O4 stage 2 (GRID): the default package's switcher (`overview-default`, the C# `Switcher`)
//! against today's Rust switcher through the parity tool (m7-plan 7's O row), over the O4
//! row's scenarios: Alt+Tab and its fade in at the product's frame cadence, Tab and Shift+Tab
//! (a slide turned mid-way), the opening by Alt+Shift+Tab (backward), the hold rule (Shift let
//! go keeps it, Alt let go activates the window chosen), Escape, a refusal, a window going
//! before, at and after the one chosen, output scales 1, 1.25, 1.5 and 2, 0–24 windows,
//! minimized and hidden windows, and config.toml's `switcher` key moved.
//!
//! Known classes (the stage-4 contract cannot say them): S1 (the backdrop is at its 0.4 from
//! the open; today's fades in with the cards over 500 ms) and S3 (the mode is Opening for its
//! 500 ms; today's is Active at once: the input is the same).

use super::diff::{GATE, Report, Row};
use super::expo_tests::{NAMES, logical};
use super::run;
use super::scenario::{Known, Script, check};
use super::world::{GroupSpec, Step, Visibility, WindowSpec, World};
use crate::app::overview::modes::sample;
use crate::testkit::fixture::OutputSpec;
use crate::testkit::input_codes::{KEY_ESC, KEY_LEFTALT, KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_TAB};

/// evdev's code of the grave key.
const KEY_GRAVE: u32 = 41;

/// A world of one 1920x1080 output at `scale` with `windows` windows (in groups 1 and 2,
/// group 1 shown; the switcher goes through them all), `minimized` and `hidden` by index.
fn world(scale: u32, windows: usize, minimized: &[usize], hidden: &[usize]) -> World {
    let (w, h) = logical(scale);
    World {
        outputs: vec![OutputSpec {
            mode: (1920, 1080),
            scale,
        }],
        groups: (1..=2)
            .map(|id| GroupSpec {
                id,
                cell: Some((id - 1, 0)),
                output: None,
            })
            .collect(),
        windows: (0..windows)
            .map(|i| {
                let k = i as f64;
                WindowSpec {
                    name: NAMES[i],
                    rect: (
                        (40.0 + 37.0 * k).min(w - 300.0).round(),
                        (30.0 + 23.0 * k).min(h - 200.0).round(),
                        (w * 0.3 + 31.0 * k).round(),
                        (h * 0.25 + 19.0 * k).round(),
                    ),
                    group: Some(if i % 3 == 2 { 2 } else { 1 }),
                    shown: if minimized.contains(&i) {
                        Visibility::Minimized
                    } else if hidden.contains(&i) {
                        Visibility::Hidden
                    } else {
                        Visibility::Shown
                    },
                }
            })
            .collect(),
        shown: vec![(0, 1)],
        config: None,
    }
}

fn report_of(world: &World, script: &[Step]) -> Report {
    run(world, script, sample::default_modes(), GATE)
}

/// S1: the backdrop's alpha in the first 500 ms (today's `BACKDROP × presence`).
fn backdrop(row: &Row) -> bool {
    row.node.ends_with("background") && row.field == "a"
}

/// S3: the phase while it opens.
fn opening_phase(row: &Row) -> bool {
    row.field == "phase" && row.rust.starts_with("Active") && row.declared.starts_with("Opening")
}

/// The switcher's known classes.
fn known() -> [Known; 2] {
    [
        Known {
            class: "S1 the backdrop does not fade in",
            rows: backdrop,
            bound: Some(0.4 + 1e-6),
        },
        Known {
            class: "S3 Opening for 500 ms (today: Active at once)",
            rows: opening_phase,
            bound: None,
        },
    ]
}

/// Alt+Tab, the fade in, Tab twice (the second mid-slide), Shift+Tab, Alt let go (the
/// policy asked to activate the window chosen, which it allows).
fn standard() -> Vec<Step> {
    let mut s = Script::new();
    s.then([Step::Key(KEY_LEFTALT, true)])
        .press(KEY_TAB)
        .sample("open 0", &[])
        .until(48)
        .sample("open 48", &[])
        .until(256)
        .sample("open 256", &[])
        .until(600)
        .sample("open", &[])
        .press(KEY_TAB)
        .until(616)
        .sample("tab 16", &[])
        .until(700)
        .sample("tab 100", &[])
        .press(KEY_TAB)
        .until(800)
        .sample("tab tab 100", &[])
        .until(1300)
        .then([Step::Key(KEY_LEFTSHIFT, true)])
        .press(KEY_TAB)
        .then([Step::Key(KEY_LEFTSHIFT, false)])
        .until(1400)
        .sample("back 100", &[])
        .until(1900)
        .sample("back rest", &[])
        .then([Step::Key(KEY_LEFTALT, false)])
        .sample("released", &[])
        .then([Step::Answer(true)])
        .until(1916)
        .sample("answered", &[]);
    s.done()
}

/// Alt+Tab, Tab, Shift+Tab and the release as today's switcher at output scales 1, 1.25, 1.5
/// and 2, with a minimized and a hidden window.
#[test]
fn alt_tab_steps_and_activates_as_today_at_each_scale() {
    for scale in [120, 150, 180, 240] {
        let report = report_of(&world(scale, 6, &[1], &[4]), &standard());
        check(&format!("scale {scale}"), &report, &known());
    }
}

/// 0 windows (neither opens), 1, 2 and 24.
#[test]
fn zero_to_twenty_four_windows() {
    for n in [0, 1, 2, 24] {
        let report = report_of(&world(120, n, &[0, 5], &[3, 9]), &standard());
        check(&format!("{n} windows"), &report, &known());
    }
}

/// Alt+Shift+Tab opens it a step back; Shift let go keeps it (the hold rule: Alt holds it);
/// Tab steps on; Escape closes it without a choice, and Alt let go then asks nothing.
#[test]
fn backward_the_hold_rule_and_escape() {
    let mut s = Script::new();
    s.then([Step::Key(KEY_LEFTALT, true), Step::Key(KEY_LEFTSHIFT, true)])
        .press(KEY_TAB)
        .sample("back open 0", &[])
        .until(300)
        .sample("back open 300", &[])
        .then([Step::Key(KEY_LEFTSHIFT, false)])
        .until(400)
        .sample("shift up", &[])
        .press(KEY_TAB)
        .until(600)
        .sample("tab", &[])
        .press(KEY_ESC)
        .sample("escape", &[])
        .until(616)
        .sample("escaped", &[])
        .then([Step::Key(KEY_LEFTALT, false)])
        .sample("alt up", &[]);
    check(
        "backward",
        &report_of(&world(120, 5, &[], &[]), &s.done()),
        &known(),
    );
}

/// A window going while it is open (the row closes up as today's `Row::close_up`, J-1261):
/// `went` is the window's place against the chosen one's after two Tabs from the second
/// window (the chosen one is the fourth): before it, the chosen one itself, after it, and the
/// last one chosen and going (the round goes on from the first).
#[test]
fn a_window_going_while_it_is_open() {
    for (case, went, tabs) in [
        ("before", "w4", 2),
        ("chosen", "w1", 2),
        ("after", "w0", 2),
        ("last", "w0", 3),
    ] {
        let mut s = Script::new();
        s.then([Step::Key(KEY_LEFTALT, true)])
            .press(KEY_TAB)
            .until(600);
        for _ in 0..tabs {
            s.press(KEY_TAB);
        }
        s.until(700)
            .sample("tabbed", &[])
            .then([Step::Unmap(went)])
            .sample("went 0", &[])
            .until(716)
            .sample("went 16", &[])
            .until(900)
            .sample("went 200", &[])
            .press(KEY_TAB)
            .until(1000)
            .sample("tab after", &[])
            .until(1500)
            .sample("rest", &[])
            .then([Step::Key(KEY_LEFTALT, false)])
            .sample("released", &[])
            .then([Step::Answer(false)])
            .until(1516)
            .sample("refused", &[]);
        check(
            &format!("going {case}"),
            &report_of(&world(120, 6, &[], &[]), &s.done()),
            &known(),
        );
    }
}

/// config.toml's `switcher` key moved to Mod+Tab with `mod = "super"`: Super+Tab opens it,
/// Tab steps while Super holds it, Super let go activates.
#[test]
fn the_switcher_key_moved_to_mod_tab() {
    let config = crate::config::parse(
        "[bindings]\nmod = \"super\"\n\"Mod+Tab\" = { action = \"switcher\" }\n",
    )
    .expect("a config");
    let mut w = world(150, 5, &[], &[]);
    w.config = Some(config);
    let mut s = Script::new();
    s.then([Step::Key(KEY_LEFTMETA, true)])
        .press(KEY_TAB)
        .until(600)
        .sample("open", &[])
        .press(KEY_TAB)
        .until(700)
        .sample("tab", &[])
        .then([Step::Key(KEY_LEFTMETA, false)])
        .sample("released", &[]);
    check("Mod+Tab", &report_of(&w, &s.done()), &known());
}

/// S4 (DEF's record; the contract's steps are the mode's declared keys): with `switcher`
/// moved to Alt+grave, today's opens a step on and steps with Alt+grave; the declared one
/// takes Tab only, so it opens on the focused window, and Alt+grave again closes it (the
/// opening binding). Every row is of this class: the whole run differs.
#[test]
fn a_switcher_key_other_than_tab_does_not_step() {
    fn after_second(_: &Row) -> bool {
        true
    }
    let config = crate::config::parse("[bindings]\n\"Alt+grave\" = { action = \"switcher\" }\n")
        .expect("a config");
    let mut w = world(120, 5, &[], &[]);
    w.config = Some(config);
    let mut s = Script::new();
    s.then([Step::Key(KEY_LEFTALT, true)])
        .press(KEY_GRAVE)
        .until(600)
        .sample("open", &[])
        .press(KEY_GRAVE)
        .until(700)
        .sample("second", &[])
        .then([Step::Key(KEY_LEFTALT, false)])
        .sample("second released", &[]);
    let report = report_of(&w, &s.done());
    let mut classes = known().into_iter().collect::<Vec<_>>();
    classes.push(Known {
        class: "S4 a switcher key other than Tab neither steps nor opens a step on",
        rows: after_second,
        bound: None,
    });
    let tallies = check("Alt+grave", &report, &classes);
    assert!(
        tallies[2].rows > 0,
        "the recorded difference shows: {report}"
    );
}

/// The only window going while it is open: today's switcher's round is empty and it closes
/// without a choice at once (`switchers_follow_windows`), the screen no longer dimmed.
#[test]
fn the_only_window_going_closes_it_at_once() {
    let mut s = Script::new();
    s.then([Step::Key(KEY_LEFTALT, true)])
        .press(KEY_TAB)
        .until(600)
        .sample("open", &[])
        .then([Step::Unmap("w0")])
        .sample("went 0", &[])
        .until(616)
        .sample("went 16", &[])
        .until(900)
        .sample("went 300", &[])
        .then([Step::Key(KEY_LEFTALT, false)])
        .sample("released", &[]);
    check(
        "the only window went",
        &report_of(&world(120, 1, &[], &[]), &s.done()),
        &known(),
    );
}

/// S5 (the verifier's record): a window coming while it is open (a new one maps with the
/// focus) joins the declared row (its source is the output's windows as they are), the cards
/// there before staying where they were and the chosen one in the middle; today's switcher
/// goes through the windows of the open only (its round). The new window's card is the only
/// difference while Tab does not go round past it.
#[test]
fn a_window_coming_while_it_is_open() {
    fn new_card(row: &Row) -> bool {
        row.node.contains("thumbnail new") && row.field == "part"
    }
    let mut s = Script::new();
    s.then([Step::Key(KEY_LEFTALT, true)])
        .press(KEY_TAB)
        .until(600)
        .sample("open", &[])
        .then([Step::Map("new", (300.0, 200.0, 640.0, 360.0))])
        .sample("came 0", &[])
        .until(616)
        .sample("came 16", &[])
        .press(KEY_TAB)
        .until(900)
        .sample("tab", &[])
        .then([Step::Key(KEY_LEFTALT, false)])
        .sample("released", &[]);
    let report = report_of(&world(120, 4, &[], &[]), &s.done());
    let mut classes = known().into_iter().collect::<Vec<_>>();
    classes.push(Known {
        class: "S5 a window coming joins the declared row",
        rows: new_card,
        bound: None,
    });
    let tallies = check("a window came", &report, &classes);
    assert!(
        tallies[2].rows > 0,
        "the recorded difference shows: {report}"
    );
}

/// A window before the chosen one going while it still fades in (the row closes up from
/// where it opened).
#[test]
fn a_window_going_while_it_opens() {
    let mut s = Script::new();
    s.then([Step::Key(KEY_LEFTALT, true)])
        .press(KEY_TAB)
        .until(96)
        .then([Step::Unmap("w5")])
        .sample("went 0", &[])
        .until(112)
        .sample("went 16", &[])
        .until(304)
        .sample("went 208", &[])
        .until(700)
        .sample("rest", &[])
        .then([Step::Key(KEY_LEFTALT, false)])
        .sample("released", &[]);
    check(
        "going while it opens",
        &report_of(&world(120, 6, &[], &[]), &s.done()),
        &known(),
    );
}

/// F1 (the verifier's record; J-6883's ratio): on an output whose logical size is not whole
/// (2560x1440 at 1.5 is 1707 logical px wide), the declared switcher's physical scale is
/// OUTPUT_WIDTH ÷ the whole logical width (2560 ÷ 1707), today's the output's own (1.5): the
/// cards are 0.0195% smaller and up to 0.49 physical px off on the output (0.58 off it).
/// The contract has no symbol of the output's scale.
#[test]
fn alt_tab_on_outputs_of_a_fractional_logical_size() {
    fn map(row: &Row) -> bool {
        row.field.starts_with("map[")
    }
    for (mode, scale) in [((2560, 1440), 180), ((1366, 768), 150)] {
        let mut w = world(scale, 6, &[1], &[4]);
        w.outputs[0].mode = mode;
        let report = report_of(&w, &standard());
        let mut classes = known().into_iter().collect::<Vec<_>>();
        classes.push(Known {
            class: "F1 the scale from a whole logical width",
            rows: map,
            bound: Some(FRACTIONAL_BOUND),
        });
        let tallies = check(&format!("{mode:?} at {scale}"), &report, &classes);
        assert!(
            tallies[2].rows > 0,
            "the recorded difference shows: {report}"
        );
    }
}

/// F1's largest map delta in the switcher (physical px), measured: 0.58 on 2560x1440 at
/// 1.5 (a card off the output; 0.49 on it), 0.29 on 1366x768 at 1.25.
const FRACTIONAL_BOUND: f64 = 0.6;

/// Two outputs, the windows on both, the pointer on the second (today's opens on the
/// output under the pointer, its windows only), then on the first with the focus on the
/// second's window.
#[test]
fn alt_tab_on_the_output_under_the_pointer() {
    let windows = |names: &[&'static str], x: f64, group: u32| {
        (names.iter().enumerate())
            .map(|(i, &name)| {
                let k = i as f64;
                WindowSpec {
                    name,
                    rect: (x + 60.0 + 70.0 * k, 50.0 + 40.0 * k, 700.0, 420.0),
                    group: Some(group),
                    shown: Visibility::Shown,
                }
            })
            .collect::<Vec<_>>()
    };
    let mut all = windows(&["w0", "w1"], 0.0, 1);
    all.extend(windows(&["w2", "w3", "w4"], 1920.0, 2));
    let w = World {
        outputs: vec![
            OutputSpec {
                mode: (1920, 1080),
                scale: 120,
            },
            OutputSpec {
                mode: (1920, 1080),
                scale: 120,
            },
        ],
        groups: vec![
            GroupSpec {
                id: 1,
                cell: Some((0, 0)),
                output: Some(0),
            },
            GroupSpec {
                id: 2,
                cell: Some((1, 0)),
                output: Some(1),
            },
        ],
        windows: all,
        shown: vec![(0, 1), (1, 2)],
        config: None,
    };
    for (name, at) in [("second", (2500.0, 500.0)), ("first", (500.0, 500.0))] {
        let mut s = Script::new();
        s.then([Step::Pointer(at.0, at.1), Step::Key(KEY_LEFTALT, true)])
            .press(KEY_TAB)
            .until(600)
            .sample("open", &[])
            .press(KEY_TAB)
            .until(1200)
            .sample("tab", &[])
            .then([Step::Key(KEY_LEFTALT, false)])
            .sample("released", &[])
            .then([Step::Answer(true)])
            .until(1216)
            .sample("answered", &[]);
        check(name, &report_of(&w, &s.done()), &known());
    }
}

/// S4's size (the verifier's): at the second Alt+grave today's switcher steps on; the
/// declared one closes without a choice (the opening binding again), nothing asked.
#[test]
fn s4_the_second_press_of_another_switcher_key() {
    let config = crate::config::parse("[bindings]\n\"Alt+grave\" = { action = \"switcher\" }\n")
        .expect("a config");
    let mut w = world(120, 5, &[], &[]);
    w.config = Some(config);
    let mut s = Script::new();
    s.then([Step::Key(KEY_LEFTALT, true)])
        .press(KEY_GRAVE)
        .until(600)
        .sample("open", &[])
        .press(KEY_GRAVE)
        .until(700)
        .sample("second", &[]);
    let report = report_of(&w, &s.done());
    let phase = report.rows_of("second", "phase");
    assert_eq!(phase.len(), 1, "{report}");
    assert!(
        phase[0].rust.starts_with("Active") && phase[0].declared == "inactive",
        "today's steps, the declared one closes without a choice: {report}"
    );
    assert!(report.rows_of("second", "asked").is_empty(), "{report}");
}

/// The pointer in the open switcher: moving over the cards, a click on one, a wheel (today's
/// switcher takes none of them).
#[test]
fn the_pointer_in_the_open_switcher() {
    let mut s = Script::new();
    s.then([Step::Pointer(100.0, 100.0), Step::Key(KEY_LEFTALT, true)])
        .press(KEY_TAB)
        .until(600)
        .then([Step::Pointer(1500.0, 540.0)])
        .sample("hover", &[(1500.0, 540.0), (960.0, 540.0)])
        .then([Step::Button(0x110, true), Step::Button(0x110, false)])
        .sample("click", &[])
        .then([Step::Wheel {
            value: 15.0,
            v120: 120,
        }])
        .until(700)
        .sample("wheel", &[])
        .then([Step::Key(KEY_LEFTALT, false)])
        .sample("released", &[])
        .then([Step::Answer(true)])
        .until(716)
        .sample("answered", &[]);
    check(
        "pointer",
        &report_of(&world(120, 5, &[], &[]), &s.done()),
        &known(),
    );
}

// --- CP-M7-4 (CX11-3, CX10-2): past 64 windows. ---

/// CX11-3 (and CX10-2): a `for_each` draws 64 items at most (the freeze's chapter 7), so the
/// mode's items are those 64: with 65 windows on the output Shift+Tab and 64 Tabs stay on
/// the drawn items (CHOICE below 64, the chosen card drawn), and the frame reads COUNT and
/// COLUMNS as 64, the count paging and cycling go by.
#[test]
fn past_64_windows_the_switcher_s_items_are_the_64_it_draws() {
    use koke_policy::contract::Command;
    use koke_time::Clock as _;
    let start = crate::app::clock::MonotonicClock.now();
    let pin = crate::app::clock::pinned::Pin::at(start);
    let mut w = world(120, 0, &[], &[]);
    w.windows = (0..65u32)
        .map(|i| WindowSpec {
            name: Box::leak(format!("w{i}").into_boxed_str()),
            rect: (
                f64::from(10 + (i % 16) * 50),
                f64::from(10 + (i / 16) * 60),
                300.0,
                200.0,
            ),
            group: Some(1),
            shown: Visibility::Shown,
        })
        .collect();
    let mut batch = vec![Command::ResetDeclarations];
    batch.extend(
        (sample::default_modes().into_iter()).map(|m| Command::DeclareOverview(Box::new(m))),
    );
    let mut side = super::world::Side::new(&w, batch, start);
    let mut t = 0;
    let mut take = |side: &mut super::world::Side, steps: &[Step]| {
        for step in steps {
            side.step(step);
        }
        t += 20;
        pin.set(super::world::after(start, t));
        side.step(&Step::At(t));
    };
    let tab = [Step::Key(KEY_TAB, true), Step::Key(KEY_TAB, false)];
    take(&mut side, &[Step::Key(KEY_LEFTALT, true)]);
    take(&mut side, &tab);
    let output = side.fixture.output_id();
    let chosen = |side: &super::world::Side| {
        let open = (side.fixture.state().open_declared(output)).expect("the switcher is open");
        let frame = open.frame.as_ref().expect("a frame");
        let drawn = (frame.draws().iter())
            .any(|node| node.item.is_some_and(|(index, _)| index == open.choice()));
        (open.choice(), frame.items.len(), drawn)
    };
    let (_, items, _) = chosen(&side);
    assert_eq!(items, 64, "the mode's items");
    take(&mut side, &[Step::Key(KEY_LEFTSHIFT, true)]);
    take(&mut side, &tab);
    take(&mut side, &[Step::Key(KEY_LEFTSHIFT, false)]);
    let (choice, _, drawn) = chosen(&side);
    assert!(
        choice < 64 && drawn,
        "Shift+Tab: item {choice}, drawn {drawn}"
    );
    for n in 0..64 {
        take(&mut side, &tab);
        let (choice, _, drawn) = chosen(&side);
        assert!(
            choice < 64 && drawn,
            "Tab {n}: item {choice}, drawn {drawn}"
        );
    }
    let state = side.fixture.state();
    let mode = std::rc::Rc::clone(&state.open_declared(output).expect("open").mode);
    assert_eq!(
        state.declared_extent(&mode, output),
        Some((64, 1.0, 64.0)),
        "COUNT, ROWS, COLUMNS"
    );
}

// --- CP-M7-4 verification (J-6964): the opening key's step is where a mode opens. ---

/// The default package's switcher as a policy's own mode with a third mode value that follows
/// CHOICE_MOTION on a slow spring.
fn switcher_following_choice_motion() -> Vec<koke_policy::contract::Command> {
    use crate::app::overview::declared::check::TARGET_ENTRY;
    use crate::fx::declared::kir::Kir;
    use koke_policy::contract::ui::{UiAnimation, UiSpring};
    use koke_policy::contract::{
        Command, EffectPrecision, IrProgram, IrSymbol, OverviewSource, OverviewSymbol,
        OverviewValue,
    };
    let mut switcher = (sample::default_modes().into_iter())
        .find(|m| {
            m.body.as_ref().is_some_and(|b| {
                b.source == OverviewSource::OutputWindows
                    && (b.entry.as_ref())
                        .is_some_and(|e| e.config_action.as_deref() == Some("switcher"))
            })
        })
        .expect("the default package's switcher");
    switcher.default_package = false;
    let mut kir = Kir::new(1, 1);
    let motion = kir.input(0);
    kir.store(0, motion);
    let body = switcher.body.as_mut().expect("a body");
    body.mode_values.push(OverviewValue {
        target: Some(IrProgram {
            code: kir.bytes(TARGET_ENTRY),
            inputs: vec![IrSymbol::Overview(OverviewSymbol::ChoiceMotion)],
        }),
        animation: Some(UiAnimation::Spring(UiSpring {
            response: 1.0,
            damping_fraction: 1.0,
        })),
        precision: EffectPrecision::Fraction,
    });
    vec![
        Command::ResetDeclarations,
        Command::DeclareOverview(Box::new(switcher)),
    ]
}

/// J-6964 (the input-time retarget): Alt+Tab opens the switcher on the round's step, not a
/// slide to it (`open_declared_mode`), so a driven value that follows CHOICE_MOTION starts at
/// rest on the step at the first frame, as it did when targets were evaluated at frames only.
#[test]
fn a_value_following_choice_motion_opens_at_rest_on_the_opening_key_s_step() {
    use koke_time::Clock as _;
    let start = crate::app::clock::MonotonicClock.now();
    let pin = crate::app::clock::pinned::Pin::at(start);
    let at = |ms| super::world::after(start, ms);
    let mut side = super::world::Side::new(
        &world(120, 3, &[], &[]),
        switcher_following_choice_motion(),
        start,
    );
    pin.set(at(100));
    for step in [
        Step::Key(KEY_LEFTALT, true),
        Step::Key(KEY_TAB, true),
        Step::Key(KEY_TAB, false),
    ] {
        side.step(&step);
    }
    let output = side.fixture.output_id();
    let first = at(116);
    pin.set(first);
    let _ = side.fixture.state_mut().scene_at(output, first);
    let open = (side.fixture.state().open_declared(output)).expect("the switcher is open");
    let step = open.choice() as f64;
    assert!(open.choice() > 0, "Alt+Tab stepped");
    let value = open.scene.mode_value(2, first);
    assert!(
        (value - step).abs() < 1e-9 && open.scene.values_rest(first),
        "at rest on the step ({step}) at the first frame: {value}"
    );
}
