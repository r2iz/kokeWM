// SPDX-License-Identifier: GPL-3.0-or-later
//! O4's stage 2 (CUBE): today's fast switcher against the default package's
//! (`overview-default`'s `FastSwitcher`, through the app's mapping) in the parity tool, within
//! m7-plan 7's O row: fx's windows in place (the chosen one whole in front, the others of its
//! output at 0.7, each output's windows drawn so: K6's reading of the nodes' alphas, judgment-log
//! 142.7, which replaced J-6754's), forward with Escape and back with
//! Shift+Escape (and Alt+Shift+Escape opening backward), the hold rule (Shift's release goes on,
//! Alt's chooses from the switcher), the chosen window or every window going while it is open,
//! a refusal, the output's scales and two outputs.
//!
//! What the contract cannot say is measured by a test of its own: config.toml's
//! `fast-switcher` moved off Escape (F1).

use super::diff::{GATE, Report};
use super::expo_tests::logical;
use super::run;
use super::world::{Step, Visibility, WindowSpec, World};
use crate::app::overview::modes::sample::default_modes;
use crate::config::Config;
use crate::testkit::fixture::OutputSpec;
use crate::testkit::input_codes::{KEY_ESC, KEY_LEFTALT, KEY_LEFTSHIFT, KEY_Q};

/// One output of `scale` (wire) at 1920x1200 (or two, side by side), the windows of the group
/// it shows: `a`, `b`, `c` (minimized), `d`, `e` (the focus: mapped last), and `config`.
fn world(scale: u32, outputs: usize, config: Option<Config>) -> World {
    let window = |name, rect, shown| WindowSpec {
        name,
        rect,
        group: None,
        shown,
    };
    World {
        outputs: vec![
            OutputSpec {
                mode: (1920, 1200),
                scale,
            };
            outputs
        ],
        groups: Vec::new(),
        windows: vec![
            window("a", (100.0, 100.0, 400.0, 300.0), Visibility::Shown),
            window("b", (200.0, 150.0, 300.0, 200.0), Visibility::Shown),
            window("c", (50.0, 50.0, 200.0, 100.0), Visibility::Minimized),
            window("d", (300.0, 120.0, 250.0, 150.0), Visibility::Shown),
            window("e", (500.0, 300.0, 300.0, 250.0), Visibility::Shown),
        ],
        shown: Vec::new(),
        config,
    }
}

fn sample(name: &str) -> Step {
    Step::Sample {
        name: name.to_owned(),
        probes: Vec::new(),
    }
}

fn press(code: u32) -> [Step; 2] {
    [Step::Key(code, true), Step::Key(code, false)]
}

/// The run of `script` in `world`, today's fast switcher against the default package's.
fn compare(world: &World, script: &[Step]) -> Report {
    run(world, script, default_modes(), GATE)
}

/// Alt+Escape with the pointer at (100, 100): it opens on the window after the focused one.
fn open() -> Vec<Step> {
    let mut steps = vec![Step::Pointer(100.0, 100.0), Step::Key(KEY_LEFTALT, true)];
    steps.extend(press(KEY_ESC));
    steps.push(Step::At(10));
    steps.push(sample("opened"));
    steps
}

/// Forward with Escape round the shown windows, back with Shift+Escape; Shift's release goes
/// on, Alt's chooses the window it is on from the switcher, and the policy allows it.
#[test]
fn forward_back_and_the_hold_rule_are_today_s() {
    for scale in [120, 150, 180, 240] {
        let mut steps = open();
        steps.extend(press(KEY_ESC));
        steps.extend([Step::At(20), sample("on")]);
        steps.extend(press(KEY_ESC));
        steps.extend([Step::At(30), sample("round")]);
        steps.push(Step::Key(KEY_LEFTSHIFT, true));
        steps.extend(press(KEY_ESC));
        steps.extend([Step::At(40), sample("back")]);
        steps.push(Step::Key(KEY_LEFTSHIFT, false));
        steps.extend([Step::At(50), sample("shift let go")]);
        steps.push(Step::Key(KEY_LEFTALT, false));
        steps.extend([
            sample("alt let go"),
            Step::Answer(true),
            Step::At(100),
            sample("after"),
        ]);
        let report = compare(&world(scale, 1, None), &steps);
        assert!(report.passes(), "scale {scale}: {report}");
        assert_eq!(report.samples, 7);
    }
}

/// Alt+Shift+Escape opens it backward (on the window before the focused one); a refusal of
/// the window chosen leaves the windows as they are.
#[test]
fn opening_backward_and_a_refusal_are_today_s() {
    let mut steps = vec![
        Step::Pointer(100.0, 100.0),
        Step::Key(KEY_LEFTALT, true),
        Step::Key(KEY_LEFTSHIFT, true),
    ];
    steps.extend(press(KEY_ESC));
    steps.extend([Step::At(10), sample("opened backward")]);
    steps.extend(press(KEY_ESC));
    steps.extend([Step::At(20), sample("back again")]);
    steps.extend([
        Step::Key(KEY_LEFTSHIFT, false),
        Step::Key(KEY_LEFTALT, false),
        sample("chosen"),
        Step::Answer(false),
        Step::At(60),
        sample("refused"),
    ]);
    let report = compare(&world(180, 1, None), &steps);
    assert!(report.passes(), "{report}");
}

/// The chosen window hides: it goes on to the next one left; that one is minimized: on
/// again; the last two go at once: it closes without a choice (today's rule: CP-M4-3 Q3-4).
/// Two outputs: it opens on the one under the pointer.
#[test]
fn the_chosen_window_going_is_today_s() {
    for outputs in [1, 2] {
        let mut steps = open();
        steps.extend([
            Step::Window("d", Visibility::Hidden),
            Step::At(20),
            sample("d hidden"),
            Step::Window("b", Visibility::Minimized),
            Step::At(30),
            sample("b minimized"),
        ]);
        steps.extend(press(KEY_ESC));
        steps.extend([
            Step::At(40),
            sample("on"),
            Step::Window("e", Visibility::Hidden),
            Step::Window("a", Visibility::Hidden),
            Step::At(50),
            sample("none left"),
            Step::Key(KEY_LEFTALT, false),
            Step::At(60),
            sample("alt let go"),
        ]);
        let report = compare(&world(180, outputs, None), &steps);
        assert!(report.passes(), "{outputs} outputs: {report}");
        assert_eq!(report.samples, 6);
    }
}

/// F3 (J-6754's reading, gone with K6 of judgment-log 142.7): a round of one window draws one
/// node, which names no alpha for the others: neither side dims anything (J-6991: the one window
/// as it is; today's dimmed every other window, other outputs' and those not in the round, to
/// 0.7). The second output keeps windows that show (CX13-4): neither side dims them.
#[test]
fn f3_a_round_of_one_window_dims_nothing() {
    let mut steps = vec![
        Step::Window("a", Visibility::Hidden),
        Step::Window("b", Visibility::Hidden),
        Step::Window("d", Visibility::Hidden),
    ];
    steps.extend(open());
    steps.extend([
        Step::Key(KEY_LEFTALT, false),
        Step::At(20),
        sample("chosen"),
    ]);
    let world = with_second_output_windows(world(180, 2, None));
    let report = compare(&world, &steps);
    assert!(report.passes(), "{report}");
    let opened = &declared_copies(&world, &steps)[0];
    assert_eq!(opened.in_place, None, "{opened:?}");
    assert!(opened.phase != "inactive", "open on its one window");
}

/// F4 (recorded): a window that comes while it is open joins the declared mode's items (its
/// source is the output's shown windows now) and Escape steps on to it; today's round keeps
/// the windows it opened with.
#[test]
fn f4_a_window_that_comes_joins_the_declared_round() {
    let mut steps = vec![Step::Window("c", Visibility::Hidden)];
    steps.extend(open());
    steps.extend([
        Step::Window("c", Visibility::Shown),
        Step::At(20),
        sample("c shown"),
    ]);
    for at in [30, 40, 50] {
        steps.extend(press(KEY_ESC));
        steps.extend([Step::At(at), sample(&format!("on {at}"))]);
    }
    let report = compare(&world(180, 1, None), &steps);
    println!("F4: {report}");
    assert!(!report.passes());
    assert!(
        (report.rows.iter()).all(|r| r.node == "in place" || r.node == "o0 in place"),
        "{report}"
    );
}

/// config.toml's `fast-switcher` on Alt+Q (F1).
fn on_alt_q() -> Config {
    crate::config::parse("[bindings]\n\"Alt+Q\" = \"fast-switcher\"\n").expect("config.toml")
}

/// F1 (recorded; the contract has no trigger for the entry's own key): config.toml's
/// `fast-switcher` on Alt+Q: today's opens on the window after the focused one (`d`) and
/// Escape steps on (`b`); the declared one opens on the focused window (`e`: Q is not one of
/// its keys) and Escape steps (`d`), so Alt's release asks for the window one behind today's
/// ([`f1_q_again_closes_the_declared_fast_switcher`]: Q again closes it). Every row is pinned,
/// down to both sides' strings (CX13-3).
#[test]
fn f1_a_fast_switcher_moved_off_escape_steps_with_escape() {
    let mut steps = vec![Step::Pointer(100.0, 100.0), Step::Key(KEY_LEFTALT, true)];
    steps.extend(press(KEY_Q));
    steps.extend([Step::At(10), sample("opened")]);
    steps.extend(press(KEY_ESC));
    steps.extend([Step::At(20), sample("escape")]);
    steps.push(Step::Key(KEY_LEFTALT, false));
    steps.extend([Step::At(30), sample("alt let go")]);
    let report = compare(&world(180, 1, Some(on_alt_q())), &steps);
    println!("F1: {report}");
    let rows: Vec<[&str; 5]> = (report.rows.iter())
        .map(|r| {
            [
                r.step.as_str(),
                r.node.as_str(),
                r.field.as_str(),
                r.rust.as_str(),
                r.declared.as_str(),
            ]
        })
        .collect();
    let want = [
        ["opened", "in place", "front", "d", "e"],
        ["opened", "in place", "windows", "a b e", "a b d"],
        ["opened", "o0 in place", "dimmed", "e b a", "d b a"],
        ["escape", "in place", "front", "b", "d"],
        ["escape", "in place", "windows", "a d e", "a b e"],
        ["escape", "o0 in place", "dimmed", "e d a", "e b a"],
        [
            "alt let go",
            "policy",
            "asked",
            "activate b (Some(Switcher))",
            "activate d (Some(Switcher))",
        ],
    ];
    assert_eq!(rows, want, "{report}");
}

/// F1 (CX13-3): Q again closes the declared fast switcher opened by Alt+Q (the key that opened
/// a mode closes it), and nothing is asked of the policy.
#[test]
fn f1_q_again_closes_the_declared_fast_switcher() {
    let mut steps = vec![Step::Pointer(100.0, 100.0), Step::Key(KEY_LEFTALT, true)];
    steps.extend(press(KEY_Q));
    steps.extend([Step::At(10), sample("opened")]);
    steps.extend(press(KEY_Q));
    steps.extend([Step::At(20), sample("q again")]);
    let copies = declared_copies(&world(180, 1, Some(on_alt_q())), &steps);
    assert!(copies[0].phase != "inactive", "opened: {:?}", copies[0]);
    assert_eq!(
        (copies[1].phase.as_str(), copies[1].asked.as_slice()),
        ("inactive", &[] as &[String]),
        "{:?}",
        copies[1]
    );
}

/// CX13-4: two outputs with windows on each: Alt+Escape opens on the output under the pointer
/// and goes round that output's windows alone, on the second output and back on the first.
#[test]
fn two_outputs_go_round_the_windows_of_the_one_under_the_pointer() {
    let world = with_second_output_windows(world(180, 2, None));
    let (w, _) = logical(180);
    let mut steps = vec![
        Step::Pointer(w + 100.0, 100.0),
        Step::Key(KEY_LEFTALT, true),
    ];
    steps.extend(press(KEY_ESC));
    steps.extend([Step::At(10), sample("second 1")]);
    for (at, name) in [(20, "second 2"), (30, "second 3")] {
        steps.extend(press(KEY_ESC));
        steps.extend([Step::At(at), sample(name)]);
    }
    steps.extend([Step::Key(KEY_LEFTALT, false), Step::Answer(true)]);
    steps.extend([Step::At(40), Step::Pointer(100.0, 100.0)]);
    steps.push(Step::Key(KEY_LEFTALT, true));
    steps.extend(press(KEY_ESC));
    steps.extend([Step::At(50), sample("first 1")]);
    for (at, name) in [(60, "first 2"), (70, "first 3")] {
        steps.extend(press(KEY_ESC));
        steps.extend([Step::At(at), sample(name)]);
    }
    let report = compare(&world, &steps);
    assert!(report.passes(), "{report}");
    let chosen: Vec<String> = (declared_copies(&world, &steps).into_iter())
        .map(|copy| copy.in_place.and_then(|p| p.front).unwrap_or_default())
        .collect();
    let (second, first) = chosen.split_at(3);
    assert!(
        second.iter().all(|n| n == "f" || n == "g"),
        "the second output's windows: {chosen:?}"
    );
    assert!(
        first
            .iter()
            .all(|n| ["a", "b", "d", "e"].contains(&n.as_str())),
        "the first output's windows: {chosen:?}"
    );
}

/// `world` with windows `f` and `g` that show on its second output too, mapped before `e` (which
/// keeps the focus).
fn with_second_output_windows(mut world: World) -> World {
    let (w, _) = logical(180);
    let at = world.windows.len() - 1;
    for (n, (name, x)) in [("f", 150.0), ("g", 400.0)].into_iter().enumerate() {
        world.windows.insert(
            at + n,
            WindowSpec {
                name,
                rect: (w + x, 120.0 + 60.0 * n as f64, 350.0, 250.0),
                group: None,
                shown: Visibility::Shown,
            },
        );
    }
    world
}

/// The declared side's copies at `steps`'s samples, alone (the default package's modes).
fn declared_copies(world: &World, steps: &[Step]) -> Vec<super::copy::Copy> {
    use koke_policy::contract::Command;
    use koke_time::Clock as _;
    let start = crate::app::clock::MonotonicClock.now();
    let pin = crate::app::clock::pinned::Pin::at(start);
    let mut batch = vec![Command::ResetDeclarations];
    batch.extend(
        default_modes()
            .into_iter()
            .map(|m| Command::DeclareOverview(Box::new(m))),
    );
    let mut side = super::world::Side::new(world, batch, start);
    let mut copies = Vec::new();
    for step in steps {
        if let Step::At(ms) = step {
            pin.set(super::world::after(start, *ms));
        }
        side.step(step);
        if let Step::Sample { probes, .. } = step {
            copies.push(side.copy(probes));
        }
    }
    copies
}

/// Opened backward with Alt+Shift+Escape, Alt let go while Shift is still down: it chooses
/// there (the hold rule waits for the modifiers but Shift), as today's.
#[test]
fn alt_let_go_before_shift_chooses_as_today_s() {
    for outputs in [1, 2] {
        let mut steps = vec![
            Step::Pointer(100.0, 100.0),
            Step::Key(KEY_LEFTALT, true),
            Step::Key(KEY_LEFTSHIFT, true),
        ];
        steps.extend(press(KEY_ESC));
        steps.extend([Step::At(10), sample("opened backward")]);
        steps.extend([
            Step::Key(KEY_LEFTALT, false),
            sample("alt let go"),
            Step::Answer(true),
            Step::Key(KEY_LEFTSHIFT, false),
            Step::At(30),
            sample("after"),
        ]);
        let report = compare(&world(150, outputs, None), &steps);
        assert!(report.passes(), "{outputs}: {report}");
    }
}

/// T-K6.6 (judgment-log 142.7; the user's Q2, J-10636): with windows on both outputs, the fast
/// switcher open on the first dims that output's other windows alone, on both sides: the
/// second output draws its windows whole while it is open there, and at every step the chosen
/// window is whole in front (D4's pin of the fast switcher's front).
#[test]
fn the_fast_switcher_dims_only_its_outputs_windows() {
    let world = with_second_output_windows(world(180, 2, None));
    let mut steps = open();
    steps.extend(press(KEY_ESC));
    steps.extend([Step::At(20), sample("on")]);
    let report = compare(&world, &steps);
    assert!(report.passes(), "{report}");
    for copy in declared_copies(&world, &steps) {
        let in_place = copy.in_place.as_ref().expect("in place");
        let front = in_place.front.clone().expect("the chosen window in front");
        assert!(
            ["a", "b", "d", "e"].contains(&front.as_str()),
            "the first output's: {front}"
        );
        let named: Vec<&str> = in_place.alphas.iter().map(|(n, _)| n.as_str()).collect();
        let mut others: Vec<&str> = ["a", "b", "d", "e"]
            .into_iter()
            .filter(|&n| n != front)
            .collect();
        others.sort_unstable();
        assert_eq!(named, others, "its round's others alone");
        assert!(
            (in_place.alphas.iter()).all(|(_, a)| (a - 0.7).abs() < 1e-9),
            "{in_place:?}"
        );
        assert!(
            copy.outputs[1].dimmed.is_empty(),
            "the second output's windows whole: {:?}",
            copy.outputs[1].dimmed
        );
        assert_eq!(
            copy.outputs[0].dimmed.len(),
            3,
            "{:?}",
            copy.outputs[0].dimmed
        );
        // M8 R2 F1-10 (b): the draw order and the second output's windows themselves.
        let first = &copy.outputs[0].windows;
        assert_eq!(
            first.first(),
            Some(&(front.clone(), 1.0)),
            "the chosen window drawn whole in front: {first:?}"
        );
        let second = &copy.outputs[1].windows;
        let mut drawn: Vec<&str> = second.iter().map(|(n, _)| n.as_str()).collect();
        drawn.sort_unstable();
        assert_eq!(drawn, ["f", "g"], "the second output's windows: {second:?}");
        assert!(
            second.iter().all(|&(_, alpha)| alpha == 1.0),
            "drawn whole: {second:?}"
        );
    }
}
