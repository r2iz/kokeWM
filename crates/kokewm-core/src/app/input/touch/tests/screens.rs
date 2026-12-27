// SPDX-License-Identifier: GPL-3.0-or-later
//! Which output a touch screen is on, and its settings (`[input.touch]`).

use koke_time::MonoTime;

use super::*;
use crate::app::outputs::MirrorView;
use crate::app::shell::heads::served::outputs_snapshot;
use crate::app::shell::heads::{HeadView, Snapshot};
use crate::config::{Config, parse};
use crate::input::{Integration, OutputId};
use crate::output::configure::HeadId;
use crate::testkit::client::IdleEvent;

fn configure(f: &mut Fixture, text: &str) {
    f.state_mut().use_config(parse(text).expect("valid"));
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
    let (laid, _) = super::super::laid(f.state(), PANEL)?;
    let at = super::super::place(f.state(), &laid, at)?;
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
    f.remove_output(panel);
    assert_eq!(spans(&f), (None, "own-unknown"), "the panel is off");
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
    assert_eq!(spans(&f), (None, "not-connected"));
    assert_eq!(touched(&f, [0.5, 0.5]), Some((1280.0, 400.0)));
}

#[test]
fn a_reload_moves_no_finger_and_takes_back_those_on_a_screen_out_of_use() {
    let (mut f, mut client, window) = with_panel();
    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 0, 10.0, 10.0);
    configure(&mut f, "[input.touch]\noutput = 'focused'");
    assert!(f.state().a_tool_or_finger_touches());
    hand.moves(&mut f, 0, 20.0, 10.0);
    let said = fingers(&mut f, &mut client);
    let down = TouchSaid::Down(0, on(window), 10.0, 10.0);
    let moved = TouchSaid::Motion(0, 20.0, 10.0);
    assert_eq!(said, [down, TouchSaid::Frame, moved, TouchSaid::Frame]);

    configure(&mut f, "[input.touch]\nenabled = false");
    assert!(fingers(&mut f, &mut client).contains(&TouchSaid::Cancel));
    assert!(!offers_touch(&mut f, &mut client));
    assert!(!f.state().a_tool_or_finger_touches());
    hand.moves(&mut f, 0, 30.0, 10.0);
    hand.up(&mut f, 0);
    hand.down(&mut f, 0, 10.0, 10.0);
    hand.up(&mut f, 0);
    assert_eq!(fingers(&mut f, &mut client), []);
    assert_at_rest(&f);

    f.state_mut().use_config(Config::default());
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
