// SPDX-License-Identifier: GPL-3.0-or-later
//! Which output a touch screen is on, and its settings (`[input.touch]`).

use koke_time::MonoTime;
use tracing::Level;

use super::*;
use crate::app::outputs::MirrorView;
use crate::app::shell::heads::served::outputs_snapshot;
use crate::app::shell::heads::{HeadView, Snapshot};
use crate::app::virtual_outputs::mode;
use crate::config::{Config, parse};
use crate::input::{Integration, OutputId};
use crate::output::configure::HeadId;
use crate::testkit::client::{IdleEvent, ShmContents};
use crate::testkit::log_capture::capture;

fn configure(f: &mut Fixture, text: &str) {
    f.use_config(parse(text).expect("valid"));
}

/// Two outputs of 1280x800 logical pixels side by side, and `screen` on none of them yet.
fn two(screen: DeviceInfo) -> Fixture {
    let mut f = Fixture::two_outputs().expect("a fixture");
    plug(&mut f, screen);
    f
}

fn name(f: &Fixture, id: OutputId) -> String {
    let (_, entry) = (f.state().outputs.iter())
        .find(|(output, _)| *output == id)
        .expect("an output");
    entry.output.name()
}

/// The monitors of the outputs.
fn heads(f: &Fixture) -> Vec<HeadView> {
    outputs_snapshot(&f.state().outputs).heads().to_vec()
}

fn monitors(f: &mut Fixture, heads: Vec<HeadView>) {
    f.state_mut().heads_are(Snapshot::new(heads), None);
}

/// What the screen spans, and why, as `kokectl input-devices` tells it.
fn spans(f: &Fixture) -> (Option<String>, &'static str) {
    let report = f.state().touch_report(PANEL).expect("a touch screen");
    (report.output, report.why)
}

/// Where a finger that comes down at `at` of the screen is on the desktop, if anywhere.
fn touched(f: &Fixture, at: [f64; 2]) -> Option<(f64, f64)> {
    let laid = super::super::laid(f.state(), PANEL)?;
    let at = laid.place(f.state(), at)?;
    Some((at.x(), at.y()))
}

fn near(a: Option<(f64, f64)>, b: (f64, f64)) -> bool {
    a.is_some_and(|a| (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3)
}

/// The fingers of a pen display, whose monitor is known by its model.
fn cintiq() -> DeviceInfo {
    DeviceInfo {
        usb_id: Some((0x056a, 0x0391)),
        integration: Integration::External,
        ..touch_screen(PANEL, "Wacom Cintiq 16 Finger")
    }
}

#[test]
fn a_touch_screen_is_on_its_own_monitor_turns_with_it_and_follows_it_to_a_mirror() {
    let mut f = two(cintiq());
    let [first, second] = f.output_ids()[..] else {
        panic!("two outputs");
    };
    let mut heads = heads(&f);
    let own = &mut heads[1].identity;
    (own.make, own.model) = ("WAC".into(), "Cintiq 16".into());
    let own = heads[1].identity.connector.clone();
    monitors(&mut f, heads.clone());
    assert_eq!(spans(&f), (Some(own.clone()), "own-model"));
    assert_eq!(touched(&f, [0.25, 0.25]), Some((1600.0, 200.0)));
    let turned = OutputFrame::new(
        Point::new(1280, 0),
        Size::new(1280, 800).expect("a mode"),
        Scale120::ONE,
        Transform::_180,
    );
    (f.state_mut()).output_changed(second, turned.expect("a frame"));
    assert!(near(touched(&f, [0.25, 0.25]), (2240.0, 600.0)));

    // It shows the first's image: 1280x800 in the middle of 1280x1000.
    f.remove_output(second);
    let id = f.state_mut().reserve_output_id();
    let view = MirrorView {
        connector: own.clone(),
        source: first,
        frame: frame((1280, 1000), 120, Transform::Normal),
        pictured: f.state().output_frame(first),
    };
    f.state_mut().mirror_shows(id, Some(view));
    heads[1].shown = None;
    monitors(&mut f, heads.clone());
    assert!(near(touched(&f, [0.25, 0.3]), (320.0, 200.0)));
    assert_eq!(spans(&f), (Some(own), "own-model"));

    // Off, it is nobody's, though another monitor is there.
    f.state_mut().mirror_gone(id);
    monitors(&mut f, heads);
    assert_eq!(spans(&f), (None, "dark"));
    assert_eq!(touched(&f, [0.25, 0.25]), None);
}

#[test]
fn a_touch_screen_of_no_known_monitor_is_likely_the_panel_or_the_only_output() {
    let mut f = Fixture::new().expect("a fixture");
    plug(&mut f, touch_screen(PANEL, "a panel"));
    connect_monitors(&mut f);
    let only = name(&f, f.output_id());
    assert_eq!(spans(&f), (Some(only), "only-output"));
    assert_eq!(touched(&f, [0.5, 0.5]), Some((640.0, 400.0)));

    let beside = |x| {
        let size = Size::new(1280, 800).expect("a mode");
        let origin = Point::new(x, 0);
        OutputFrame::new(origin, size, Scale120::ONE, Transform::Normal).expect("a frame")
    };
    f.plug_output("DP-7", beside(1280), HeadId(7));
    let without = heads(&f);
    monitors(&mut f, without);
    assert_eq!(spans(&f), (None, "own-unknown"));
    assert_eq!(touched(&f, [0.5, 0.5]), Some((1280.0, 400.0)));

    let panel = f.plug_output("eDP-1", beside(2560), HeadId(8));
    let with = heads(&f);
    monitors(&mut f, with);
    assert_eq!(spans(&f), (Some("eDP-1".into()), "likely-built-in"));
    assert_eq!(touched(&f, [0.5, 0.5]), Some((3200.0, 400.0)));
    // Off, it is still the panel's: nothing the fingers on it mean is elsewhere.
    f.remove_output(panel);
    assert_eq!(spans(&f), (None, "dark"));
    assert_eq!(touched(&f, [0.5, 0.5]), None);
}

/// What the user says goes before what the monitors tell, for each screen by itself.
#[test]
fn a_touch_screen_is_where_its_entry_puts_it() {
    let mut f = two(touch_screen(PANEL, "a panel"));
    let second = f.output_ids()[1];
    let name = name(&f, second);
    configure(
        &mut f,
        &format!(
            "[input.touch]\noutput = 'layout'\n[[input.device]]\nname = 'a panel'\n\
             touch = {{ output = '{name}' }}"
        ),
    );
    assert_eq!(spans(&f), (Some(name), "configured"));
    assert_eq!(touched(&f, [0.5, 0.5]), Some((1920.0, 400.0)));
    configure(&mut f, "[input.touch]\noutput = 'DP-99'");
    assert_eq!(spans(&f), (None, "away"));
    assert_eq!(touched(&f, [0.5, 0.5]), None);
}

/// A virtual output is apart from the monitors (ADR-051), but a screen may be put on one: its
/// fingers are there, and not at the monitors' edge.
#[test]
fn a_touch_screen_may_be_on_a_virtual_output() {
    let mut f = two(touch_screen(PANEL, "a panel"));
    let mode = mode(1280, 720, 60).expect("a mode");
    f.state_mut().want_virtual_output(mode).expect("room");
    let made = f.follow_virtual_outputs()[0];
    configure(&mut f, "[input.touch]\noutput = 'VIRTUAL-1'");
    assert_eq!(spans(&f), (Some("VIRTUAL-1".into()), "configured"));
    let area = f.state().output_frame(made).expect("an output");
    let area = area.logical_rect().to_f64();
    let quarter = (
        area.left() + area.width() / 4.0,
        area.top() + area.height() / 4.0,
    );
    let at = touched(&f, [0.25, 0.25]);
    assert!(near(at, quarter), "{at:?} is not {quarter:?}");
}

/// Touches the middle of the screen, where a window of `client`'s is on every output: whether
/// anything came of it.
fn does_something(f: &mut Fixture, client: &mut TestClient) -> bool {
    told(f, client);
    let mut hand = Hand::new(PANEL);
    let middle = [0.5, 0.5];
    hand.does(f, &[(0, FingerAction::Down(middle))]);
    hand.does(f, &[(0, FingerAction::Motion([0.51, 0.5]))]);
    hand.up(f, 0);
    assert_at_rest(f);
    told(f, client) != (vec![], vec![])
}

/// A window of `client`'s in the middle of the output at `x`.
fn in_the_middle(f: &mut Fixture, client: &mut TestClient, x: f64) {
    f.map_toplevel(client).expect("a window");
    let id = *window_ids(f).last().expect("a window");
    place_window(f, id, x + 620.0, 380.0);
}

/// The picture under the fingers is not there: what they do is for nobody, whatever other
/// outputs show, for a client that takes the fingers and for one that does not.
#[test]
fn a_screen_whose_output_is_not_connected_works_nothing() {
    for takes_fingers in [true, false] {
        let mut f = two(touch_screen(PANEL, "a panel"));
        let [first, second] = f.output_ids()[..] else {
            panic!("two outputs");
        };
        connect_monitors(&mut f);
        let mut client = f.connect().expect("a client");
        f.roundtrip(&mut client).expect("a roundtrip");
        if takes_fingers {
            client.take_touch().expect("the fingers");
        }
        in_the_middle(&mut f, &mut client, 0.0);
        in_the_middle(&mut f, &mut client, 1280.0);
        in_the_middle(&mut f, &mut client, 640.0);
        let own = name(&f, second);
        configure(&mut f, &format!("[input.touch]\noutput = '{own}'"));
        assert!(does_something(&mut f, &mut client));

        // Its video is unplugged, its USB is not.
        f.remove_output(second);
        connect_monitors(&mut f);
        assert_eq!(spans(&f), (None, "away"));
        assert!(!does_something(&mut f, &mut client));
        // Connected, but not driven.
        let mut heads = heads(&f);
        let mut off = heads[0].clone();
        off.identity.connector = own.clone();
        off.shown = None;
        heads.push(off);
        monitors(&mut f, heads);
        assert_eq!(spans(&f), (None, "dark"));
        assert!(!does_something(&mut f, &mut client));

        let frame = f.state().output_frame(first).expect("a frame");
        let again = OutputFrame::new(
            Point::new(1280, 0),
            frame.mode_size(),
            frame.scale(),
            Transform::Normal,
        );
        f.plug_output(&own, again.expect("a frame"), HeadId(9));
        connect_monitors(&mut f);
        assert_eq!(spans(&f), (Some(own), "configured"), "back");
        assert!(does_something(&mut f, &mut client));
    }
}

#[test]
fn a_screen_whose_output_is_not_connected_works_no_agents_panel() {
    let (mut f, _client, _) = with_panel();
    let peer = f.state_mut().agent_connect(200).expect("an agent");
    let id = window_ids(&f)[0];
    let scope = crate::app::agent::Scope::Window(id);
    f.state_mut().agent_propose(peer, scope).expect("asked");
    let output = f.output_id();
    let state = f.state_mut();
    assert!(!state.agent_panels(output).is_empty());
    let shown = crate::output::FrameId(state.agent_revision());
    state.agent_submitted(output, shown);
    state.agent_shown(output, shown);
    let points = (0..200).flat_map(|y| (0..320).map(move |x| (x, y)));
    let buttons: Vec<_> = points
        .map(|(x, y)| Point::new(f64::from(x) * 4.0 + 1.0, f64::from(y) * 4.0 + 1.0))
        .filter(|at| f.state().agent_button_at(*at).is_some())
        .collect();
    assert!(!buttons.is_empty());
    configure(&mut f, "[input.touch]\noutput = 'DP-99'");
    let revision = f.state().agent_revision();
    let mut hand = Hand::new(PANEL);
    for at in buttons {
        hand.down(&mut f, 0, at.x(), at.y());
        hand.up(&mut f, 0);
    }
    assert_eq!(f.state().agent_revision(), revision, "nothing was decided");
    assert_at_rest(&f);
}

/// The monitor under the fingers, found by itself, is unplugged and its USB is not: no other
/// becomes its own, however alike.
#[test]
fn a_screen_whose_monitor_went_takes_no_other_for_its_own() {
    let size = [294.0, 165.0];
    let external = DeviceInfo {
        size_mm: Some(size),
        integration: Integration::External,
        ..touch_screen(PANEL, "a touch controller")
    };
    let like = |view: &mut HeadView, make: &str, model: &str, serial: &str| {
        view.identity.make = make.into();
        view.identity.model = model.into();
        view.identity.serial = serial.into();
        view.physical_mm = (294, 165);
    };
    // Its own, by its size alone, then beside one that is alike.
    let mut f = two(external.clone());
    let mut client = f.connect().expect("a client");
    in_the_middle(&mut f, &mut client, 0.0);
    in_the_middle(&mut f, &mut client, 1280.0);
    let mut both = heads(&f);
    like(&mut both[0], "AUS", "MB13", "1");
    like(&mut both[1], "ILI", "Touch 13", "2");
    let own = both[1].identity.connector.clone();
    let mut alone = both.clone();
    alone[0].physical_mm = (597, 336);
    monitors(&mut f, alone);
    assert_eq!(spans(&f), (Some(own.clone()), "only-output"));
    assert!(
        does_something(&mut f, &mut client),
        "the user sees it there"
    );
    monitors(&mut f, both.clone());
    assert_eq!(spans(&f), (None, "own-unknown"), "either may be");
    let second = f.output_ids()[1];
    f.remove_output(second);
    monitors(&mut f, both[..1].to_vec());
    assert_eq!(spans(&f), (None, "away"));
    assert!(!does_something(&mut f, &mut client));

    // Moved to another connector, it is the same monitor.
    let mut moved = both[1].clone();
    moved.identity.connector = both[0].identity.connector.clone();
    monitors(&mut f, vec![moved]);
    let connector = both[0].identity.connector.clone();
    assert_eq!(spans(&f), (Some(connector), "only-output"));
    assert!(does_something(&mut f, &mut client));

    // Only the laptop's own panel is there: what is plugged in is not under it.
    let mut f = Fixture::new().expect("a fixture");
    let mut client = f.connect().expect("a client");
    in_the_middle(&mut f, &mut client, 0.0);
    let mut laptop = heads(&f);
    laptop[0].identity.connector = "eDP-1".into();
    monitors(&mut f, laptop);
    plug(&mut f, external);
    assert_eq!(spans(&f), (None, "away"));
    assert!(!does_something(&mut f, &mut client));
}

/// Two monitors may be under the fingers from the start, and one of them goes: the other is no
/// surer to be the screen's for that, as the device may be on the one that went.
#[test]
fn a_screen_that_may_be_on_either_monitor_is_not_on_the_one_left() {
    let external = DeviceInfo {
        size_mm: Some([294.0, 165.0]),
        integration: Integration::External,
        ..touch_screen(PANEL, "a touch controller")
    };
    let mut f = Fixture::two_outputs().expect("two outputs");
    let mut client = f.connect().expect("a client");
    in_the_middle(&mut f, &mut client, 0.0);
    let mut both = heads(&f);
    for (view, (make, model)) in both.iter_mut().zip([("AUS", "MB13"), ("ILI", "Touch 13")]) {
        view.identity.make = make.into();
        view.identity.model = model.into();
        view.physical_mm = (294, 165);
    }
    monitors(&mut f, both.clone());
    plug(&mut f, external.clone());
    assert_eq!(spans(&f), (None, "own-unknown"));

    let second = f.output_ids()[1];
    f.remove_output(second);
    monitors(&mut f, both[..1].to_vec());
    assert_eq!(spans(&f), (None, "may-be-away"));
    assert!(!does_something(&mut f, &mut client));
    // Nor on one that takes the place of the one that went.
    let mut third = both[1].clone();
    third.identity.model = "Touch 14".into();
    monitors(&mut f, vec![third]);
    assert_eq!(spans(&f), (None, "may-be-away"));
    monitors(&mut f, both[..1].to_vec());

    // What the user says goes before it.
    let own = both[0].identity.connector.clone();
    configure(&mut f, &format!("[input.touch]\noutput = '{own}'"));
    assert_eq!(spans(&f), (Some(own.clone()), "configured"));
    assert!(does_something(&mut f, &mut client));
    configure(&mut f, "");
    assert_eq!(spans(&f), (None, "may-be-away"));

    // Its cable is plugged in again, with that monitor alone.
    unplug(&mut f, PANEL);
    plug(&mut f, external);
    assert_eq!(spans(&f), (Some(own), "only-output"));
    told(&mut f, &mut client);
    assert!(does_something(&mut f, &mut client));
}

/// The monitors of a dock come one after the other: which was there first tells nothing, unless a
/// finger worked the screen as it was on that one.
#[test]
fn a_monitor_that_only_came_first_is_not_the_screens_for_that() {
    for worked in [false, true] {
        let mut f = two(touch_screen(PANEL, "a touch controller"));
        let mut client = f.connect().expect("a client");
        in_the_middle(&mut f, &mut client, 0.0);
        let mut both = heads(&f);
        for (view, model) in both.iter_mut().zip(["27M2V", "PA279"]) {
            view.identity.model = model.into();
        }
        let first = both[0].identity.connector.clone();
        monitors(&mut f, both[..1].to_vec());
        assert_eq!(spans(&f), (Some(first.clone()), "only-output"));
        if worked {
            assert!(does_something(&mut f, &mut client));
        }
        monitors(&mut f, both.clone());
        assert_eq!(spans(&f), (None, "own-unknown"));

        monitors(&mut f, both[..1].to_vec());
        let left = if worked {
            (Some(first), "only-output")
        } else {
            (None, "may-be-away")
        };
        assert_eq!(spans(&f), left, "worked: {worked}");
        assert_eq!(does_something(&mut f, &mut client), worked);
        // The one that came first goes.
        monitors(&mut f, both.clone());
        monitors(&mut f, both[1..].to_vec());
        assert_eq!(spans(&f).0, None, "worked: {worked}");
    }
}

/// A monitor whose EDID is read late is that one still, not another that went.
#[test]
fn a_monitor_that_told_nothing_at_first_leaves_no_doubt() {
    let external = DeviceInfo {
        size_mm: Some([294.0, 165.0]),
        integration: Integration::External,
        ..touch_screen(PANEL, "a touch controller")
    };
    let mut f = two(external);
    let mut told = heads(&f);
    for (view, (model, size)) in told
        .iter_mut()
        .zip([("Touch 13", (294, 165)), ("27M2V", (597, 336))])
    {
        (view.identity.make, view.identity.model) = ("ILI".into(), model.into());
        view.physical_mm = size;
    }
    let own = told[0].identity.connector.clone();
    let mut untold = told.clone();
    let late = &mut untold[1];
    (late.identity.make, late.identity.model) = (String::new(), String::new());
    late.physical_mm = (0, 0);
    monitors(&mut f, untold.clone());
    assert_eq!(spans(&f), (None, "own-unknown"));
    monitors(&mut f, told);
    assert_eq!(spans(&f), (Some(own), "only-output"));

    // One that went before it told is a doubt still.
    let mut f = two(DeviceInfo {
        size_mm: Some([294.0, 165.0]),
        integration: Integration::External,
        ..touch_screen(PANEL, "a touch controller")
    });
    monitors(&mut f, untold.clone());
    monitors(&mut f, untold[..1].to_vec());
    assert_eq!(spans(&f), (None, "may-be-away"));
}

/// Of two of its maker's, the one that was there alone as the screen came is its own no more than
/// the other, until a finger worked it.
#[test]
fn a_monitor_of_the_maker_that_came_first_is_a_guess() {
    for worked in [false, true] {
        let mut f = Fixture::two_outputs().expect("two outputs");
        let mut both = heads(&f);
        for (view, model) in both.iter_mut().zip(["0x3A5B", "0x3A5C"]) {
            view.identity.make = "WAC".into();
            view.identity.model = model.into();
        }
        let first = both[0].identity.connector.clone();
        monitors(&mut f, both[..1].to_vec());
        plug(&mut f, cintiq());
        let mut client = f.connect().expect("a client");
        in_the_middle(&mut f, &mut client, 0.0);
        assert_eq!(spans(&f), (Some(first.clone()), "own-maker"));
        if worked {
            assert!(does_something(&mut f, &mut client));
        }
        monitors(&mut f, both.clone());
        assert_eq!(spans(&f), (None, "own-ambiguous"));

        monitors(&mut f, both[..1].to_vec());
        let left = if worked {
            (Some(first), "own-maker")
        } else {
            (None, "may-be-away")
        };
        assert_eq!(spans(&f), left, "worked: {worked}");
        assert_eq!(does_something(&mut f, &mut client), worked);
    }
}

/// The monitor whose EDID was never read went, and another one is on its connector now.
#[test]
fn a_monitor_that_comes_after_an_untold_one_went_does_not_tell_of_it() {
    let mut f = two(DeviceInfo {
        size_mm: Some([294.0, 165.0]),
        integration: Integration::External,
        ..touch_screen(PANEL, "a touch controller")
    });
    let mut told = heads(&f);
    let facts = [("Touch 13", (294, 165)), ("27M2V", (597, 336))];
    for (view, (model, size)) in told.iter_mut().zip(facts) {
        (view.identity.make, view.identity.model) = ("ILI".into(), model.into());
        view.physical_mm = size;
    }
    let mut untold = told.clone();
    (untold[1].identity.make, untold[1].identity.model) = (String::new(), String::new());
    untold[1].physical_mm = (0, 0);
    monitors(&mut f, untold.clone());
    monitors(&mut f, untold[..1].to_vec());
    assert_eq!(spans(&f), (None, "may-be-away"));
    monitors(&mut f, told);
    assert_eq!(spans(&f), (None, "may-be-away"));
}

/// A laptop or a tablet has one panel, whose EDID may be read late, and lost again: the screen on
/// it works all the while, whenever it came and whenever a finger touched it first.
#[test]
fn the_only_panel_keeps_its_screen_whenever_its_edid_is_read() {
    #[derive(Copy, Clone, Debug, PartialEq)]
    enum Step {
        Comes,
        Tells,
        Tap,
        TellsNothing,
    }
    use Step::{Comes, Tap, Tells, TellsNothing};
    let orders = [
        &[Comes, Tells][..],
        &[Comes, Tap, Tells],
        &[Comes, Tells, Tap],
        &[Tells, Comes],
        &[Tells, Comes, Tap, TellsNothing],
        &[Tells, Comes, TellsNothing],
        &[Comes, Tap, Tells, Tap, TellsNothing, Tells],
        &[Comes, Tells, TellsNothing, Tap, Tells],
    ];
    let screens = [
        ("eDP-1", Integration::Unknown),
        ("eDP-1", Integration::Internal),
        ("DSI-1", Integration::Internal),
        // Of an all-in-one, whose panel is on no connector of a laptop's.
        ("DP-1", Integration::Unknown),
    ];
    for (connector, integration) in screens {
        for order in orders {
            let mut f = Fixture::new().expect("a fixture");
            let first = f.output_id();
            let frame = f.state().output_frame(first).expect("a frame");
            f.plug_output(connector, frame, HeadId(8));
            f.remove_output(first);
            let mut client = f.connect().expect("a client");
            in_the_middle(&mut f, &mut client, 0.0);
            let mut panel = heads(&f);
            let mut is = |f: &mut Fixture, make: &str, model: &str| {
                let identity = &mut panel[0].identity;
                (identity.make, identity.model) = (make.into(), model.into());
                monitors(f, panel.clone());
            };
            is(&mut f, "", "");
            for step in order {
                match step {
                    Comes => plug(
                        &mut f,
                        DeviceInfo {
                            integration,
                            ..touch_screen(PANEL, "a panel")
                        },
                    ),
                    Tells => is(&mut f, "LGD", "0x06B8"),
                    TellsNothing => is(&mut f, "", ""),
                    Tap => assert!(does_something(&mut f, &mut client), "{order:?}"),
                }
            }
            let what = format!("{connector} {integration:?} {order:?}");
            assert_eq!(spans(&f).0.as_deref(), Some(connector), "{what}");
            assert!(does_something(&mut f, &mut client), "{what}");
        }
    }
}

/// A monitor beside a laptop's panel that goes again before a finger touched the screen on that:
/// the screen is on the panel all the while, whichever came first and whenever the EDID is read.
#[test]
fn a_laptops_panel_keeps_its_screen_as_a_monitor_comes_and_goes() {
    #[derive(Copy, Clone, Debug, PartialEq)]
    enum Step {
        Screen,
        Beside,
        Alone,
        Tells,
    }
    use Step::{Alone, Beside, Screen, Tells};
    let orders = [
        [Screen, Beside, Alone, Tells],
        [Screen, Beside, Tells, Alone],
        [Screen, Tells, Beside, Alone],
        [Beside, Screen, Tells, Alone],
        [Beside, Screen, Alone, Tells],
        [Tells, Beside, Screen, Alone],
    ];
    for integration in [Integration::Unknown, Integration::Internal] {
        for order in orders {
            let mut f = Fixture::new().expect("a fixture");
            let first = f.output_id();
            let frame = f.state().output_frame(first).expect("a frame");
            f.plug_output("eDP-1", frame, HeadId(8));
            f.remove_output(first);
            let mut client = f.connect().expect("a client");
            in_the_middle(&mut f, &mut client, 0.0);
            let mut panel = heads(&f).remove(0);
            let mut other = panel.clone();
            (other.id, other.shown) = (HeadId(9), None);
            other.identity.connector = "DP-3".into();
            (other.identity.make, other.identity.model) = ("DEL".into(), "U2720Q".into());
            let mut is_alone = true;
            for step in order {
                match step {
                    Screen => {
                        let screen = touch_screen(PANEL, "a panel");
                        plug(
                            &mut f,
                            DeviceInfo {
                                integration,
                                ..screen
                            },
                        );
                    }
                    Beside | Alone => is_alone = step == Alone,
                    Tells => {
                        (panel.identity.make, panel.identity.model) =
                            ("LGD".into(), "0x06B8".into());
                    }
                }
                let beside = (!is_alone).then(|| other.clone());
                monitors(&mut f, [panel.clone()].into_iter().chain(beside).collect());
                if f.state().touch_report(PANEL).is_some() {
                    let on = spans(&f).0;
                    assert_eq!(
                        on.as_deref(),
                        Some("eDP-1"),
                        "{integration:?} {order:?} {step:?}"
                    );
                }
            }
            assert!(
                does_something(&mut f, &mut client),
                "{integration:?} {order:?}"
            );
        }
    }
}

/// The log says once that `output` may name the monitor of a screen that is in doubt.
#[test]
fn a_screen_in_doubt_is_told_of_once() {
    for (text, times) in [("", 1), ("[input.touch]\noutput = 'layout'", 0)] {
        let mut f = Fixture::two_outputs().expect("two outputs");
        configure(&mut f, text);
        let both = heads(&f);
        monitors(&mut f, both.clone());
        plug(&mut f, touch_screen(PANEL, "a panel"));
        let ((), log) = capture(|| {
            for _ in 0..2 {
                monitors(&mut f, both[..1].to_vec());
                monitors(&mut f, both.clone());
            }
        });
        let warned = log.at_or_above(Level::WARN);
        let of_it: Vec<_> = (warned.iter())
            .filter(|event| event.field("name") == Some("a panel"))
            .collect();
        assert_eq!(of_it.len(), times, "{text:?}: {of_it:?}");
        assert!(of_it.iter().all(|event| event.message.contains("`output`")));
    }
}

/// What tells the monitor better than what left two is taken.
#[test]
fn a_monitor_that_is_surely_the_screens_ends_the_doubt() {
    let mut f = two(cintiq());
    let mut both = heads(&f);
    connect_monitors(&mut f);
    for (view, model) in both.iter_mut().zip(["0x3A5B", "0x3A5C"]) {
        view.identity.make = "WAC".into();
        view.identity.model = model.into();
    }
    monitors(&mut f, both.clone());
    assert_eq!(spans(&f), (None, "own-ambiguous"), "two of its maker's");
    monitors(&mut f, both[..1].to_vec());
    assert_eq!(spans(&f), (None, "may-be-away"), "one is left");
    both[1].identity.model = "Cintiq 16".into();
    let own = both[1].identity.connector.clone();
    monitors(&mut f, both);
    assert_eq!(spans(&f), (Some(own), "own-model"));
}

/// A mirror goes dark with what it shows, and keeps its place in the table.
#[test]
fn a_screen_on_a_mirror_that_is_dark_works_nothing() {
    let mut f = Fixture::new().expect("a fixture");
    plug(&mut f, touch_screen(PANEL, "a panel"));
    let mut client = f.connect().expect("a client");
    in_the_middle(&mut f, &mut client, 0.0);
    let id = f.state_mut().reserve_output_id();
    let view = MirrorView {
        connector: "DP-9".into(),
        source: f.output_id(),
        frame: frame((1280, 800), 120, Transform::Normal),
        pictured: f.state().output_frame(f.output_id()),
    };
    f.state_mut().set_mirror_lit(id, true);
    f.state_mut().mirror_shows(id, Some(view.clone()));
    let mut both = heads(&f);
    let mut mirror = both[0].clone();
    mirror.identity.connector = "DP-9".into();
    mirror.shown = None;
    both.push(mirror);
    monitors(&mut f, both);
    configure(&mut f, "[input.touch]\noutput = 'DP-9'");
    assert_eq!(spans(&f), (Some("DP-9".into()), "configured"));
    assert!(does_something(&mut f, &mut client));
    f.state_mut().set_mirror_lit(id, false);
    assert_eq!(spans(&f), (None, "dark"));
    assert!(!does_something(&mut f, &mut client));
    // On again, it is black until the output's image is there.
    f.state_mut().set_mirror_lit(id, true);
    assert_eq!(spans(&f), (None, "dark"));
    assert!(!does_something(&mut f, &mut client));
    f.state_mut().mirror_shows(id, Some(view));
    assert!(does_something(&mut f, &mut client));
}

/// The glass ends where the output does: the last of it is the output's, whatever is beside
/// it, lit or not, however the screen is laid on it.
#[test]
fn a_finger_at_the_edge_of_its_output_is_on_it() {
    // Beside each other, and one above the other: the second begins where the first ends.
    for (beside, edges) in [
        ((1280, 0), [[1.0, 0.5], [1.2, 0.5]]),
        ((0, 800), [[0.5, 1.0], [0.5, 1.2]]),
    ] {
        for (lit, mirrored) in [(true, false), (false, false), (true, true)] {
            let what = format!("{beside:?}, lit: {lit}, mirrored: {mirrored}");
            let mut f = two(touch_screen(PANEL, "a panel"));
            let [first, second] = f.output_ids()[..] else {
                panic!("two outputs");
            };
            let at = |(x, y)| {
                let size = Size::new(1280, 800).expect("a mode");
                let origin = Point::new(x, y);
                let frame = OutputFrame::new(origin, size, Scale120::ONE, Transform::Normal);
                frame.expect("a frame")
            };
            f.change_outputs(&[(first, at((0, 0))), (second, at(beside))]);
            connect_monitors(&mut f);
            let mut own = f.connect().expect("a client");
            let mut others = f.connect().expect("a client");
            for (client, (x, y)) in [(&mut own, (0, 0)), (&mut others, beside)] {
                f.roundtrip(client).expect("a roundtrip");
                client.take_touch().expect("the fingers");
                let contents = ShmContents::White {
                    width: 1280,
                    height: 800,
                };
                let window = f.map_toplevel_with(client, contents, |_, _| Ok(()));
                window.expect("a window");
                let id = *window_ids(&f).last().expect("a window");
                place_window(&mut f, id, f64::from(x), f64::from(y));
                told(&mut f, client);
            }
            told(&mut f, &mut own);
            let mut output = name(&f, first);
            if mirrored {
                // Black above and below, or beside it.
                let id = f.state_mut().reserve_output_id();
                let size = if beside.0 == 0 {
                    (1280, 1000)
                } else {
                    (1600, 800)
                };
                let view = MirrorView {
                    connector: "DP-9".into(),
                    source: first,
                    frame: frame(size, 120, Transform::Normal),
                    pictured: f.state().output_frame(first),
                };
                f.state_mut().mirror_shows(id, Some(view));
                output = "DP-9".into();
            }
            configure(&mut f, &format!("[input.touch]\noutput = '{output}'"));
            f.state_mut().set_output_lit(second, lit);
            for edge in edges {
                let mut hand = Hand::new(PANEL);
                hand.does(&mut f, &[(0, FingerAction::Down(edge))]);
                hand.up(&mut f, 0);
                let said = fingers(&mut f, &mut own);
                assert!(matches!(said[0], TouchSaid::Down(..)), "{what} {said:?}");
                assert_eq!(told(&mut f, &mut others), (vec![], vec![]), "{what}");
            }
        }
    }
}

/// A finger beside a window's edge takes the edge, but not that of a window on the output
/// beside its own.
#[test]
fn a_finger_takes_no_edge_on_another_output() {
    use crate::testkit::client::DecorationMode;
    let mut f = two(touch_screen(PANEL, "a panel"));
    connect_monitors(&mut f);
    let first = name(&f, f.output_ids()[0]);
    configure(&mut f, &format!("[input.touch]\noutput = '{first}'"));
    let mut client = f.connect().expect("a client");
    let window = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(window, Some(DecorationMode::Server))
        .expect("a decoration");
    client.commit(window).expect("committed");
    f.roundtrip(&mut client).expect("a roundtrip");
    client.ack_configure_and_attach(window).expect("mapped");
    f.roundtrip(&mut client).expect("a roundtrip");
    let id = window_ids(&f)[0];
    let takes = |f: &mut Fixture, x: f64| {
        // The frame's left edge is at `x`.
        let shown = f.state().shown_frame(id).expect("a frame");
        let at = f.state().windows.rect(id).expect("a window").origin();
        place_window(f, id, at.x() + x - shown.left(), 300.0);
        let mut hand = Hand::new(PANEL);
        hand.down(f, 0, x - 6.0, 320.0);
        let takes = f.state().interactive.is_active();
        hand.up(f, 0);
        takes
    };
    assert!(takes(&mut f, 1200.0), "beside a window on its own");
    assert!(!takes(&mut f, 1280.0), "beside one on the next");
}

/// A monitor that only tells another size than before is looked at again, once.
#[test]
fn a_monitor_that_tells_another_size_is_looked_at_again() {
    let mut f = two(DeviceInfo {
        size_mm: Some([344.0, 194.0]),
        ..cintiq()
    });
    let mut heads = heads(&f);
    heads[1].identity.make = "WAC".into();
    heads[1].physical_mm = (344, 194);
    let own = heads[1].identity.connector.clone();
    monitors(&mut f, heads.clone());
    assert_eq!(spans(&f), (Some(own.clone()), "own-maker"));
    heads[1].physical_mm = (522, 294);
    monitors(&mut f, heads.clone());
    assert_eq!(spans(&f), (None, "own-unknown"), "far from its size");
    assert_eq!(f.state().heads.connected(), &heads[..], "taken in");
    heads[1].physical_mm = (0, 0);
    monitors(&mut f, heads);
    assert_eq!(spans(&f), (Some(own), "own-maker"));
}

#[test]
fn a_reload_moves_no_finger_and_takes_back_those_on_a_screen_out_of_use() {
    let (mut f, mut client, window) = with_panel();
    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 0, 10.0, 10.0);
    configure(&mut f, "[input.touch]\noutput = 'focused'");
    assert!(f.state().is_touched(PANEL));
    hand.moves(&mut f, 0, 20.0, 10.0);
    let said = fingers(&mut f, &mut client);
    let down = TouchSaid::Down(0, on(window), 10.0, 10.0);
    let moved = TouchSaid::Motion(0, 20.0, 10.0);
    assert_eq!(said, [down, TouchSaid::Frame, moved, TouchSaid::Frame]);

    configure(&mut f, "[input.touch]\nenabled = false");
    assert!(fingers(&mut f, &mut client).contains(&TouchSaid::Cancel));
    assert!(!offers_touch(&mut f, &mut client));
    assert!(!f.state().input.touches.touches());
    hand.moves(&mut f, 0, 30.0, 10.0);
    hand.up(&mut f, 0);
    hand.down(&mut f, 0, 10.0, 10.0);
    hand.up(&mut f, 0);
    assert_eq!(fingers(&mut f, &mut client), []);
    assert_at_rest(&f);

    f.use_config(Config::default());
    assert!(offers_touch(&mut f, &mut client));
    f.roundtrip(&mut client).expect("a roundtrip");
    hand.down(&mut f, 0, 10.0, 10.0);
    assert_eq!(fingers(&mut f, &mut client), [down, TouchSaid::Frame]);
    hand.up(&mut f, 0);
}

/// One screen out of use leaves the other's fingers alone.
#[test]
fn the_seat_has_fingers_while_one_screen_is_in_use() {
    let mut f = Fixture::new().expect("a fixture");
    configure(
        &mut f,
        "[[input.device]]\nname = 'a panel'\ntouch = { enabled = false }",
    );
    let (mut client, _) = aware(&mut f);
    plug(&mut f, touch_screen(PANEL, "a panel"));
    assert!(!offers_touch(&mut f, &mut client));
    let other = DeviceId(6);
    plug(&mut f, touch_screen(other, "another"));
    assert!(offers_touch(&mut f, &mut client));
    f.roundtrip(&mut client).expect("a roundtrip");
    Hand::new(PANEL).down(&mut f, 0, 10.0, 10.0);
    assert_eq!(fingers(&mut f, &mut client), []);
    Hand::new(other).down(&mut f, 0, 10.0, 10.0);
    assert_eq!(fingers(&mut f, &mut client).len(), 2);
    unplug(&mut f, other);
    assert!(!offers_touch(&mut f, &mut client));
    assert_at_rest(&f);
}

/// A touch that wakes a dark output means nothing that it did not show.
#[test]
fn a_finger_on_an_output_that_is_off_is_nobodys() {
    for output in ["auto", "layout"] {
        let (mut f, mut client, _) = with_panel();
        configure(&mut f, &format!("[input.touch]\noutput = '{output}'"));
        let id = f.output_id();
        f.state_mut().set_output_lit(id, false);
        let mut hand = Hand::new(PANEL);
        hand.down(&mut f, 0, 10.0, 10.0);
        f.state_mut().set_output_lit(id, true);
        hand.moves(&mut f, 0, 20.0, 10.0);
        hand.up(&mut f, 0);
        assert_eq!(told(&mut f, &mut client), (vec![], vec![]), "{output}");
        assert_at_rest(&f);
        hand.down(&mut f, 0, 10.0, 10.0);
        hand.up(&mut f, 0);
        assert_eq!(fingers(&mut f, &mut client).len(), 4, "{output}");
    }
}

/// What a screen that is not used tells is no sign of the user.
#[test]
fn a_screen_out_of_use_keeps_nobody_awake() {
    for used in [true, false] {
        let (mut f, mut client, _) = with_panel();
        configure(&mut f, &format!("[input.touch]\nenabled = {used}"));
        let notification = client.idle_notification(500, false).expect("one");
        f.roundtrip(&mut client).expect("a roundtrip");
        let due = f.state_mut().follow_idle(MonoTime::ORIGIN);
        f.state_mut().follow_idle(due.expect("a countdown"));
        f.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(client.idle_events(notification), [IdleEvent::Idled]);
        Hand::new(PANEL).down(&mut f, 0, 10.0, 10.0);
        f.roundtrip(&mut client).expect("a roundtrip");
        let resumed = client.idle_events(notification).len() == 2;
        assert_eq!(resumed, used);
    }
}
