// SPDX-License-Identifier: GPL-3.0-or-later
//! A stroke has one set of settings from its press to its end, whether or not the press waits
//! for the policy's answer; and nothing keeps a tablet's settings once its stroke is over.

use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;

use koke_dbus::logind::SleepDelay;

use super::*;
use crate::app::input::{forget_contacts, release_held};
use crate::app::policy::RequestId;
use crate::config::{Config, parse};
use crate::testkit::input_codes::{BTN_LEFT, BTN_RIGHT, BTN_STYLUS};

fn with(text: &str) -> Config {
    parse(&format!("[input.tablet]\n{text}\n")).expect("valid")
}

fn answered(f: &mut Fixture, awaited: RequestId) {
    f.state_mut().policy.pretend_answered(awaited);
    release_held(f.state_mut());
    f.state_mut().follow_placed_devices();
}

fn x(f: &Fixture) -> f64 {
    f.state().pointer_location().x()
}

/// A setting of the tablet as `kokectl input-devices` tells it.
fn setting(f: &Fixture, key: &str) -> String {
    setting_of(f, TABLET, key)
}

fn setting_of(f: &Fixture, tablet: DeviceId, key: &str) -> String {
    let report = f.state().tablet_report(tablet).expect("a tablet");
    let mut settings = report.settings.into_iter();
    settings.find(|(k, _)| *k == key).expect("such a key").1
}

#[test]
fn a_reload_in_a_stroke_leaves_how_the_pen_moves_the_pointer() {
    // `waits`: the press waits for the policy's answer as the reload comes. `later`: the
    // press comes in the loop iteration of the reload, after it.
    for (waits, later) in [(false, false), (true, false), (false, true)] {
        let what = format!("waits: {waits}, later: {later}");
        let (mut f, _client, _) = without_support();
        f.use_config(with("relative = true"));
        f.pointer_at(100.0, 400.0);
        let mut pen = Hand::pen();
        pen.at = [0.8, 0.5];
        pen.does(&mut f, ToolAction::ProximityIn);
        let awaited = waits.then(|| f.state_mut().policy.pretend_awaiting());
        if later {
            f.state_mut().use_config(with("relative = false"));
            pen.tip(&mut f, true);
        } else {
            pen.tip(&mut f, true);
            f.use_config(with("relative = false"));
        }
        if let Some(awaited) = awaited {
            answered(&mut f, awaited);
        }
        pen.delta = [5.0, 0.0];
        pen.does(&mut f, ToolAction::Axis);
        assert_eq!(x(&f), 105.0, "{what}");
        assert_eq!(setting(&f, "relative"), "true", "{what}: as it is");
        pen.tip(&mut f, false);
        assert_eq!(x(&f), 105.0, "{what}");
        pen.does(&mut f, ToolAction::Axis);
        assert_eq!(x(&f), 1024.0, "{what}: over");
        assert_eq!(setting(&f, "relative"), "false", "{what}");
    }
}

#[test]
fn a_reload_in_a_stroke_leaves_its_pressure_and_its_buttons() {
    let (mut f, mut client, _) = with_tablet();
    let mut pen = Hand::pen();
    pen.comes(&mut f, 10.0, 10.0);
    pen.tip(&mut f, true);
    told(&mut f, &mut client);
    f.use_config(with("pressure_range = [0.5, 1.0]"));
    pen.axes.pressure = Some(0.25);
    pen.does(&mut f, ToolAction::Axis);
    let (said, _) = told(&mut f, &mut client);
    assert!(
        matches!(said[..], [ToolSaid::Pressure(16383 | 16384), ..]),
        "{said:?}"
    );
    pen.axes.pressure = Some(0.0);
    pen.does(&mut f, ToolAction::Tip(false));
    pen.goes(&mut f);
    told(&mut f, &mut client);
    pen.comes(&mut f, 10.0, 10.0);
    pen.axes.pressure = Some(0.25);
    pen.does(&mut f, ToolAction::Tip(true));
    let (said, _) = told(&mut f, &mut client);
    let pressed = |said: &ToolSaid| matches!(said, ToolSaid::Pressure(p) if *p > 0);
    assert!(!said.iter().any(pressed), "the next one's: {said:?}");
    pen.tip(&mut f, false);

    let (mut f, mut client, _) = without_support();
    f.use_config(with("buttons = ['right', 'none', 'none']"));
    let mut pen = Hand::pen();
    pen.comes(&mut f, 10.0, 10.0);
    pen.tip(&mut f, true);
    f.use_config(with("buttons = ['middle', 'none', 'none']"));
    pen.button(&mut f, BTN_STYLUS, true);
    pen.button(&mut f, BTN_STYLUS, false);
    pen.tip(&mut f, false);
    let (_, pointer) = told(&mut f, &mut client);
    let buttons: Vec<u32> = (pointer.iter())
        .filter_map(|event| match event {
            SeatEvent::Button { button, .. } => Some(*button),
            _ => None,
        })
        .collect();
    assert_eq!(buttons, [BTN_LEFT, BTN_RIGHT, BTN_RIGHT, BTN_LEFT]);
}

/// A stroke on one tablet keeps no other tablet's settings.
#[test]
fn a_stroke_keeps_the_settings_of_its_own_tablet_alone() {
    let (mut f, _client, _) = without_support();
    let other = DeviceId(8);
    plug(&mut f, tablet(other, "another"));
    Hand::pen().tip(&mut f, true);
    assert!(f.state().is_touched(TABLET));
    assert!(!f.state().is_touched(other));
    f.use_config(with("left_handed = true"));
    let turned = |f: &Fixture, id| {
        let report = f.state().tablet_report(id).expect("a tablet");
        (report.settings.iter()).any(|(k, v)| *k == "left_handed" && v == "true")
    };
    assert!(!turned(&f, TABLET));
    assert!(turned(&f, other));
}

/// The same pen on another tablet: libinput may tell nothing more of the first.
#[test]
fn a_tool_that_touches_another_tablet_no_longer_touches_the_first() {
    let (mut f, _client, _) = without_support();
    let other = DeviceId(8);
    plug(&mut f, tablet(other, "another"));
    let mut pen = Hand::pen();
    pen.tip(&mut f, true);
    pen.tablet = other;
    pen.does(&mut f, ToolAction::ProximityIn);
    assert!(!f.state().is_touched(TABLET));
    // Without a serial they are two tools.
    let mut one = Hand::new(TABLET, tool(TabletToolType::Pen, 0));
    let mut two = Hand::new(other, tool(TabletToolType::Pen, 0));
    one.tip(&mut f, true);
    two.does(&mut f, ToolAction::ProximityIn);
    assert!(f.state().is_touched(TABLET));
    one.tip(&mut f, false);
    assert!(!f.state().is_touched(TABLET));
}

/// Every way a stroke ends, the press delivered or waiting for the policy's answer: nothing is
/// held, no click comes of it unless the user lifted the pen, and the settings that waited are
/// the tablet's.
#[test]
fn every_end_of_a_stroke_lets_the_settings_in() {
    type Ends = (&'static str, fn(&mut Fixture, &mut Hand));
    let sleeps = |f: &mut Fixture| {
        let (_logind, given) = UnixStream::pair().expect("a pair");
        let delay = SleepDelay::holding(OwnedFd::from(given));
        f.state_mut().prepare_for_sleep(delay);
    };
    let ends: [Ends; 9] = [
        ("the pen lifts", |f, pen| pen.tip(f, false)),
        ("the pen is gone", |f, pen| pen.goes(f)),
        ("the tablet goes", |f, pen| {
            unplug(f, pen.tablet);
            // It comes back as another device.
            pen.tablet = DeviceId(TABLET.0 + 1);
            plug(f, tablet(pen.tablet, "a tablet"));
        }),
        ("a reset", |f, _| f.inject(InputEvent::PointerReset)),
        ("a pause", |f, _| {
            f.state_mut().session_pausing();
            f.inject(InputEvent::PointerReset);
        }),
        ("the pointer leaves", |f, _| {
            f.inject(InputEvent::PointerLeft)
        }),
        ("a sleep is announced", |_, _| {}),
        ("the machine woke", |f, _| {
            f.state_mut().resumed_from_sleep()
        }),
        ("the time slept shows", |f, _| {
            forget_contacts(f.state_mut());
        }),
    ];
    for (what, end) in ends {
        for waits in [false, true] {
            let what = format!("{what}, waits: {waits}");
            let (mut f, mut client, _) = without_support();
            let mut pen = Hand::pen();
            pen.comes(&mut f, 10.0, 10.0);
            let awaited = waits.then(|| f.state_mut().policy.pretend_awaiting());
            pen.tip(&mut f, true);
            f.use_config(with("left_handed = true"));
            assert_eq!(setting(&f, "left_handed"), "false", "{what}: a stroke");
            if what.starts_with("a sleep") {
                sleeps(&mut f);
            } else {
                end(&mut f, &mut pen);
            }
            if let Some(awaited) = awaited {
                answered(&mut f, awaited);
            }
            f.state_mut().follow_placed_devices();
            let left_handed = setting_of(&f, pen.tablet, "left_handed");
            assert_eq!(left_handed, "true", "{what}");
            assert!(!f.state().is_touched(pen.tablet), "{what}");
            assert!(f.state().input.held.is_empty(), "{what}");
            assert_at_rest(&f);
            told(&mut f, &mut client);
            // The next one works.
            pen.does(&mut f, ToolAction::ProximityOut);
            pen.comes(&mut f, 1270.0, 790.0);
            pen.tip(&mut f, true);
            assert!(f.state().is_touched(pen.tablet), "{what}");
            pen.tip(&mut f, false);
            let (_, pointer) = told(&mut f, &mut client);
            let clicked = [true, false].map(|pressed| SeatEvent::Button {
                button: BTN_LEFT,
                pressed,
            });
            assert!(pointer.ends_with(&clicked), "{what}: {pointer:?}");
        }
    }
}

/// The machine sleeps with the pen on a client's button: it is no click.
#[test]
fn a_sleep_takes_the_press_back() {
    for waits in [false, true] {
        let (mut f, mut client, _) = without_support();
        let mut pen = Hand::pen();
        pen.comes(&mut f, 10.0, 10.0);
        let awaited = waits.then(|| f.state_mut().policy.pretend_awaiting());
        pen.tip(&mut f, true);
        told(&mut f, &mut client);
        forget_contacts(f.state_mut());
        if let Some(awaited) = awaited {
            answered(&mut f, awaited);
        }
        let (_, pointer) = told(&mut f, &mut client);
        let released = |event: &SeatEvent| matches!(event, SeatEvent::Button { .. });
        let left = |event: &SeatEvent| matches!(event, SeatEvent::PointerLeave { .. });
        let at = pointer.iter().position(left);
        assert!(at.is_some() || waits, "{pointer:?}");
        assert!(!pointer.iter().any(released), "{waits}: {pointer:?}");
        assert_at_rest(&f);
    }
}
