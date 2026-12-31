// SPDX-License-Identifier: GPL-3.0-or-later
//! A touch has one set of settings from the finger's coming down to its going up, whether or
//! not it waits for the policy's answer; and no finger, delivered or waiting, outlives what
//! ends it.

use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;

use koke_dbus::logind::SleepDelay;
use koke_time::MonoTime;
use smithay::backend::input::{TabletToolCapabilities, TabletToolDescriptor, TabletToolType};

use super::TouchSaid::{Cancel, Down, Frame, Motion, Up};
use super::*;
use crate::app::input::{forget_contacts, release_held, repeat};
use crate::app::policy::RequestId;
use crate::config::{Config, parse};
use crate::input::OutputId;
use crate::input::tablet::{TabletInfo, ToolAction, ToolAxes, ToolEvent};

const TABLET: DeviceId = DeviceId(7);

pub(super) fn config(text: &str) -> Config {
    parse(text).expect("valid")
}

pub(super) fn answered(f: &mut Fixture, awaited: RequestId) {
    f.state_mut().policy.pretend_answered(awaited);
    release_held(f.state_mut());
    f.state_mut().follow_placed_devices();
}

fn setting(f: &Fixture, key: &str) -> String {
    setting_of(f, PANEL, key)
}

fn setting_of(f: &Fixture, screen: DeviceId, key: &str) -> String {
    let report = f.state().touch_report(screen).expect("a touch screen");
    let mut settings = report.settings.into_iter();
    settings.find(|(k, _)| *k == key).expect("such a key").1
}

fn announce_sleep(f: &mut Fixture) {
    let (_logind, given) = UnixStream::pair().expect("a pair");
    let delay = SleepDelay::holding(OwnedFd::from(given));
    f.state_mut().prepare_for_sleep(delay);
}

/// A client that takes no finger, with one window (64x48) at the origin, and a touch screen.
fn unaware() -> (Fixture, TestClient) {
    let mut f = Fixture::new().expect("a fixture");
    plug(&mut f, touch_screen(PANEL, "a panel"));
    let mut client = f.connect().expect("a client");
    f.map_toplevel(&mut client).expect("a window");
    told(&mut f, &mut client);
    (f, client)
}

/// A finger that waits for the policy's answer while its screen is taken out of use and into
/// use again, or while the machine sleeps, never comes down: nobody told when it went up.
#[test]
fn a_finger_that_waits_does_not_outlive_its_screen_or_a_sleep() {
    type Ends = (&'static str, fn(&mut Fixture, &mut Hand));
    let ends: [Ends; 4] = [
        ("out of use and in use again", |f, hand| {
            f.use_config(config("[input.touch]\nenabled = false"));
            hand.up(f, 0);
            f.use_config(Config::default());
        }),
        ("in use again with the finger there", |f, _| {
            f.use_config(config("[input.touch]\nenabled = false"));
            f.use_config(Config::default());
        }),
        ("a sleep", |f, _| {
            announce_sleep(f);
            f.state_mut().resumed_from_sleep();
        }),
        ("the time slept shows", |f, _| {
            forget_contacts(f.state_mut())
        }),
    ];
    for (what, end) in ends {
        for takes_fingers in [true, false] {
            let what = format!("{what}, wl_touch: {takes_fingers}");
            let (mut f, mut client) = if takes_fingers {
                let (f, client, _) = with_panel();
                (f, client)
            } else {
                unaware()
            };
            let awaited = f.state_mut().policy.pretend_awaiting();
            let mut hand = Hand::new(PANEL);
            hand.down(&mut f, 0, 10.0, 10.0);
            end(&mut f, &mut hand);
            answered(&mut f, awaited);
            let late = MonoTime::from_since_origin(Duration::from_secs(60));
            assert_eq!(f.state().input_deadline(), None, "{what}");
            repeat(f.state_mut(), late);
            let (said, pointer) = told(&mut f, &mut client);
            assert_eq!((said, pointer), (vec![], vec![]), "{what}");
            assert!(!f.state().agent_input_busy(), "{what}");
            assert_at_rest(&f);
            hand.up(&mut f, 0);
            assert!(!f.state().is_touched(PANEL), "{what}");
            // The client asks for the fingers anew, should they have been gone.
            told(&mut f, &mut client);
            told(&mut f, &mut client);
            let mut hand = Hand::new(PANEL);
            hand.down(&mut f, 0, 10.0, 10.0);
            hand.up(&mut f, 0);
            let (said, pointer) = told(&mut f, &mut client);
            let works = if takes_fingers {
                matches!(said[..], [Down(0, ..), Frame, Up(0), Frame])
            } else {
                pointer
                    .iter()
                    .any(|event| matches!(event, SeatEvent::Button { .. }))
            };
            assert!(works, "{what}: {said:?} {pointer:?}");
        }
    }
}

/// What waits beside the finger keeps its order when the finger is forgotten.
#[test]
fn what_waits_beside_a_forgotten_finger_goes_on() {
    use crate::testkit::input_codes::{KEY_A, KEY_LEFTSHIFT};
    let (mut f, mut client) = unaware();
    client.take_seat_events();
    let awaited = f.state_mut().policy.pretend_awaiting();
    f.key(KEY_LEFTSHIFT, true);
    Hand::new(PANEL).down(&mut f, 0, 10.0, 10.0);
    f.key(KEY_A, true);
    f.key(KEY_A, false);
    f.key(KEY_LEFTSHIFT, false);
    forget_contacts(f.state_mut());
    answered(&mut f, awaited);
    f.roundtrip(&mut client).expect("a roundtrip");
    let keys = client.keys();
    let typed = [
        (KEY_LEFTSHIFT, true),
        (KEY_A, true),
        (KEY_A, false),
        (KEY_LEFTSHIFT, false),
    ];
    assert_eq!(keys, typed);
    assert_at_rest(&f);
}

/// The finger that wakes a dark output does only that, though the output is lit by the time
/// the policy answered; one beside it on an output that was lit is a finger.
#[test]
fn a_finger_on_an_output_that_was_dark_as_it_came_down_is_nobodys() {
    for output in ["auto", "layout"] {
        let (mut f, mut client, _) = with_panel();
        f.use_config(config(&format!("[input.touch]\noutput = '{output}'")));
        let id = f.output_id();
        f.state_mut().set_output_lit(id, false);
        let awaited = f.state_mut().policy.pretend_awaiting();
        let mut hand = Hand::new(PANEL);
        hand.down(&mut f, 0, 10.0, 10.0);
        f.state_mut().set_output_lit(id, true);
        hand.moves(&mut f, 0, 20.0, 10.0);
        answered(&mut f, awaited);
        hand.moves(&mut f, 0, 10.0, 10.0);
        hand.up(&mut f, 0);
        assert_eq!(told(&mut f, &mut client), (vec![], vec![]), "{output}");
        assert_at_rest(&f);
    }

    let mut f = Fixture::two_outputs().expect("two outputs");
    f.use_config(config("[input.touch]\noutput = 'layout'"));
    plug(&mut f, touch_screen(PANEL, "a panel"));
    let (mut client, _) = aware(&mut f);
    let window = window_ids(&f)[0];
    let [first, second]: [OutputId; 2] = f.output_ids().try_into().expect("two outputs");
    for (dark, lit_x, dark_x) in [(second, 0.0, 0.5), (first, 0.5, 0.0)] {
        place_window(&mut f, window, lit_x * 2560.0, 0.0);
        f.state_mut().set_output_lit(dark, false);
        let awaited = f.state_mut().policy.pretend_awaiting();
        let mut hand = Hand::new(PANEL);
        let place = |x: f64| [x + 0.004, 0.0125];
        hand.does(
            &mut f,
            &[
                (0, FingerAction::Down(place(dark_x))),
                (1, FingerAction::Down(place(lit_x))),
            ],
        );
        f.state_mut().set_output_lit(dark, true);
        answered(&mut f, awaited);
        let said = fingers(&mut f, &mut client);
        assert!(matches!(said[..], [Down(0, ..), Frame]), "{said:?}");
        // The slot is no other finger's by then.
        hand.does(&mut f, &[(0, FingerAction::Motion(place(lit_x)))]);
        hand.up(&mut f, 0);
        assert_eq!(fingers(&mut f, &mut client), []);
        hand.up(&mut f, 1);
        assert_eq!(fingers(&mut f, &mut client), [Up(0), Frame]);
        assert_at_rest(&f);
    }
}

/// The screen lost that a finger went up: the next one in its slot, on a dark output, ends it.
#[test]
fn a_finger_on_a_dark_output_ends_the_one_that_was_in_its_slot() {
    let (mut f, mut client, _) = with_panel();
    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 0, 10.0, 10.0);
    fingers(&mut f, &mut client);
    let id = f.output_id();
    f.state_mut().set_output_lit(id, false);
    hand.down(&mut f, 0, 10.0, 10.0);
    f.state_mut().set_output_lit(id, true);
    assert_eq!(fingers(&mut f, &mut client).last(), Some(&Cancel));
    hand.up(&mut f, 0);
    assert_eq!(fingers(&mut f, &mut client), []);
    assert_at_rest(&f);
}

/// A reload while a finger is down, or waits, is for the next touch, for every finger of the
/// screen; another screen follows it at once.
#[test]
fn a_reload_in_a_touch_is_for_the_next_one() {
    for waits in [false, true] {
        let mut f = Fixture::two_outputs().expect("two outputs");
        let names: Vec<String> = (f.state().outputs.iter())
            .map(|(_, entry)| entry.output.name())
            .collect();
        let on = |name: &str| config(&format!("[input.touch]\noutput = '{name}'"));
        f.use_config(on(&names[0]));
        plug(&mut f, touch_screen(PANEL, "a panel"));
        let other = DeviceId(6);
        plug(&mut f, touch_screen(other, "another"));
        let (mut client, _) = aware(&mut f);
        let awaited = waits.then(|| f.state_mut().policy.pretend_awaiting());
        let mut hand = Hand::new(PANEL);
        hand.down(&mut f, 0, 10.0, 10.0);
        assert!(f.state().is_touched(PANEL) && !f.state().is_touched(other));
        f.use_config(on(&names[1]));
        let first = format!("{:?}", names[0]);
        let second = format!("{:?}", names[1]);
        assert_eq!(setting(&f, "output"), first, "{waits}: as it is");
        if let Some(awaited) = awaited {
            answered(&mut f, awaited);
        }
        hand.down(&mut f, 1, 30.0, 10.0);
        hand.up(&mut f, 0);
        hand.moves(&mut f, 1, 40.0, 10.0);
        let said = fingers(&mut f, &mut client);
        assert!(
            matches!(
                said[..],
                [
                    Down(0, _, 10.0, 10.0),
                    Frame,
                    Down(1, _, 30.0, 10.0),
                    Frame,
                    Up(0),
                    Frame,
                    Motion(1, 40.0, 10.0),
                    Frame
                ]
            ),
            "{waits}: {said:?}"
        );
        assert_eq!(setting(&f, "output"), first, "{waits}: one is down still");
        hand.up(&mut f, 1);
        assert_eq!(setting(&f, "output"), second, "{waits}");
        fingers(&mut f, &mut client);
        hand.down(&mut f, 0, 10.0, 10.0);
        assert_eq!(fingers(&mut f, &mut client), [], "on the other output");
        hand.up(&mut f, 0);
    }
}

/// Every way a touch ends, delivered or waiting: the settings that waited are the screen's.
#[test]
fn every_end_of_a_touch_lets_the_settings_in() {
    type Ends = (&'static str, fn(&mut Fixture, &mut Hand));
    let ends: [Ends; 9] = [
        ("the finger lifts", |f, hand| hand.up(f, 0)),
        ("the screen takes it back", |f, hand| {
            hand.does(f, &[(0, FingerAction::Cancel)]);
        }),
        ("the screen goes", |f, hand| {
            unplug(f, PANEL);
            *hand = Hand::new(DeviceId(8));
            plug(f, touch_screen(hand.screen, "a panel"));
        }),
        ("a reset", |f, _| f.inject(InputEvent::PointerReset)),
        ("a pause", |f, _| {
            f.state_mut().session_pausing();
            f.inject(InputEvent::PointerReset);
        }),
        ("the pointer leaves", |f, _| {
            f.inject(InputEvent::PointerLeft)
        }),
        ("a sleep is announced", |f, _| announce_sleep(f)),
        ("the machine woke", |f, _| {
            f.state_mut().resumed_from_sleep()
        }),
        ("the time slept shows", |f, _| {
            forget_contacts(f.state_mut())
        }),
    ];
    for (what, end) in ends {
        for waits in [false, true] {
            let what = format!("{what}, waits: {waits}");
            let (mut f, mut client, _) = with_panel();
            let awaited = waits.then(|| f.state_mut().policy.pretend_awaiting());
            let mut hand = Hand::new(PANEL);
            hand.down(&mut f, 0, 10.0, 10.0);
            f.use_config(config("[input.touch]\noutput = 'focused'"));
            assert_eq!(setting(&f, "output"), "\"auto\"", "{what}: a touch");
            end(&mut f, &mut hand);
            if let Some(awaited) = awaited {
                answered(&mut f, awaited);
            }
            f.state_mut().follow_placed_devices();
            let output = setting_of(&f, hand.screen, "output");
            assert_eq!(output, "\"focused\"", "{what}");
            assert!(!f.state().is_touched(PANEL), "{what}");
            assert!(f.state().input.held.is_empty(), "{what}");
            assert_at_rest(&f);
            told(&mut f, &mut client);
            // The client asks for the fingers anew, should they have been gone.
            f.roundtrip(&mut client).expect("a roundtrip");
            let mut hand = Hand::new(hand.screen);
            hand.down(&mut f, 0, 10.0, 10.0);
            hand.up(&mut f, 0);
            let said = fingers(&mut f, &mut client);
            assert!(
                matches!(said[..], [Down(0, ..), Frame, Up(0), Frame]),
                "{what}: {said:?}"
            );
        }
    }
}

/// Its fingers are nobody's, and are still counted.
#[test]
fn a_screen_out_of_use_follows_a_reload_once_the_finger_on_it_is_gone() {
    let (mut f, mut client, _) = with_panel();
    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 0, 10.0, 10.0);
    f.use_config(config("[input.touch]\nenabled = false"));
    assert_eq!(setting(&f, "enabled"), "false", "at once");
    f.use_config(Config::default());
    assert_eq!(setting(&f, "enabled"), "false", "the finger is there");
    hand.moves(&mut f, 0, 20.0, 10.0);
    assert_eq!(setting(&f, "enabled"), "false");
    hand.up(&mut f, 0);
    assert_eq!(setting(&f, "enabled"), "true");
    assert!(offers_touch(&mut f, &mut client));
    assert_at_rest(&f);
}

/// The pen does `action` at `at` of its tablet, a pen display.
pub(super) fn pen(f: &mut Fixture, action: ToolAction, at: [f64; 2]) {
    f.inject(InputEvent::Tablet(Box::new(ToolEvent {
        tablet: TABLET,
        tool: TabletToolDescriptor {
            tool_type: TabletToolType::Pen,
            hardware_serial: 0xabcd,
            hardware_id_wacom: 0x802,
            capabilities: TabletToolCapabilities::all(),
        },
        action,
        at,
        delta: [0.0, 0.0],
        axes: ToolAxes::default(),
        wheel: (0.0, 0),
        time_us: 1,
    })));
}

/// Two outputs with a window at the origin of each (the first has the focus), a pen display
/// and a touch screen, set as `text` says with the outputs' names.
pub(super) fn pen_and_fingers(
    text: impl Fn(&str, &str) -> String,
) -> (Fixture, [String; 2], [WindowId; 2]) {
    let mut f = Fixture::two_outputs().expect("two outputs");
    let names: Vec<String> = (f.state().outputs.iter())
        .map(|(_, entry)| entry.output.name())
        .collect();
    let names: [String; 2] = names.try_into().expect("two outputs");
    f.use_config(config(&text(&names[0], &names[1])));
    plug(&mut f, touch_screen(PANEL, "a panel"));
    let tablet = TabletInfo {
        display: true,
        syspath: None,
    };
    plug(
        &mut f,
        DeviceInfo {
            tablet: Some(tablet),
            ..DeviceInfo::new(TABLET, "a pen display")
        },
    );
    let mut client = f.connect().expect("a client");
    f.map_toplevel(&mut client).expect("a window");
    f.map_toplevel(&mut client).expect("a window");
    let ids: [WindowId; 2] = window_ids(&f).try_into().expect("two windows");
    place_window(&mut f, ids[0], 0.0, 0.0);
    place_window(&mut f, ids[1], 1280.0, 0.0);
    focus(&mut f, ids[0]);
    (f, names, ids)
}

pub(super) fn focus(f: &mut Fixture, id: WindowId) {
    f.state_mut()
        .apply_effect(crate::app::policy::bridge::Effect::Wm(WmOp::Focus(Some(
            id,
        ))));
}

/// Whose palm a finger is, is where the pen and the finger are, not where either screen would
/// be put by now.
#[test]
fn a_palm_is_told_by_where_the_finger_came_down() {
    let text = |_: &str, second: &str| {
        format!("[input.touch]\noutput = 'focused'\n[input.tablet]\noutput = '{second}'")
    };
    let (mut f, _, ids) = pen_and_fingers(text);
    let mut palm = Hand::new(PANEL);
    let far = [0.5, 0.5];
    // On the first output; the pen comes to the second.
    palm.does(&mut f, &[(0, FingerAction::Down(far))]);
    focus(&mut f, ids[1]);
    pen(&mut f, ToolAction::ProximityIn, far);
    assert!(!f.state().input.touches.fingers[0].over, "no palm");
    pen(&mut f, ToolAction::ProximityOut, far);
    palm.up(&mut f, 0);
    // On the second, whence the focus goes.
    palm.does(&mut f, &[(0, FingerAction::Down(far))]);
    focus(&mut f, ids[0]);
    pen(&mut f, ToolAction::ProximityIn, far);
    assert!(f.state().input.touches.fingers[0].over, "a palm");
    pen(&mut f, ToolAction::ProximityOut, far);
    palm.up(&mut f, 0);
    assert_at_rest(&f);
}

#[test]
fn a_palm_is_told_by_where_the_pen_draws() {
    let text = |_: &str, second: &str| {
        format!("[input.touch]\noutput = '{second}'\n[input.tablet]\noutput = 'focused'")
    };
    let (mut f, _, ids) = pen_and_fingers(text);
    let far = [0.5, 0.5];
    let kept = |f: &mut Fixture| {
        let mut palm = Hand::new(PANEL);
        palm.does(f, &[(0, FingerAction::Down(far))]);
        let kept = !f.state().input.touches.touches();
        palm.up(f, 0);
        kept
    };
    focus(&mut f, ids[1]);
    pen(&mut f, ToolAction::ProximityIn, far);
    pen(&mut f, ToolAction::Tip(true), far);
    assert!(kept(&mut f));
    focus(&mut f, ids[0]);
    assert!(kept(&mut f), "it draws on the second still");
    pen(&mut f, ToolAction::Tip(false), far);
    pen(&mut f, ToolAction::Tip(true), far);
    focus(&mut f, ids[1]);
    assert!(!kept(&mut f), "it draws on the first");
    pen(&mut f, ToolAction::Tip(false), far);
    pen(&mut f, ToolAction::ProximityOut, far);
}

fn swipe_up(distance: u32, program: &str) -> Config {
    config(&format!(
        "[input.touch.gestures]\ndistance = {distance}\ninertia_ms = 0\n\
         [[input.touch.gestures.bindings]]\nfingers = 3\ngesture = 'swipe-up'\n\
         spawn = ['{program}']"
    ))
}

/// Three fingers at (600..680, `y`).
fn three(y: f64, action: fn([f64; 2]) -> FingerAction) -> [(i32, FingerAction); 3] {
    [0, 1, 2].map(|slot| (slot, action(at(600.0 + 40.0 * f64::from(slot), y))))
}

#[test]
fn a_reload_in_a_gesture_changes_neither_what_it_does_nor_how_far_it_goes() {
    // `told`: the gesture is the desktop's as the reload comes.
    for told in [true, false] {
        let (mut f, _client, _) = with_panel();
        f.use_config(swipe_up(240, "before"));
        let mut hand = Hand::new(PANEL);
        hand.does(&mut f, &three(500.0, FingerAction::Down));
        if told {
            hand.does(&mut f, &three(440.0, FingerAction::Motion));
        }
        f.use_config(swipe_up(80, "after"));
        hand.does(&mut f, &three(440.0, FingerAction::Motion));
        hand.does(&mut f, &three(439.0, FingerAction::Motion));
        hand.does(&mut f, &[(0, FingerAction::Up)]);
        assert_eq!(f.backend().programs.len(), 0, "{told}: a quarter of it");
        for slot in [1, 2] {
            hand.up(&mut f, slot);
        }
        // The reload is for the next one.
        hand.does(&mut f, &three(500.0, FingerAction::Down));
        hand.does(&mut f, &three(440.0, FingerAction::Motion));
        for slot in 0..3 {
            hand.up(&mut f, slot);
        }
        let programs = format!("{:?}", f.backend().programs);
        assert!(programs.contains("after"), "{told}: {programs}");
        assert_eq!(f.backend().programs.len(), 1, "{told}: {programs}");
        assert_at_rest(&f);
    }
}

/// What a gesture does is each screen's own: a finger on one, in use or not, keeps no other to
/// what the configuration said before.
#[test]
fn a_finger_on_one_screen_keeps_no_other_to_the_gestures_of_before() {
    let other = DeviceId(6);
    for in_use in [true, false] {
        let mut f = Fixture::new().expect("a fixture");
        plug(&mut f, touch_screen(PANEL, "a panel"));
        plug(&mut f, touch_screen(other, "another"));
        f.use_config(swipe_up(240, "before"));
        let mut rests = Hand::new(PANEL);
        rests.down(&mut f, 0, 10.0, 10.0);
        let mut after = swipe_up(80, "after");
        if !in_use {
            let off = "[[input.device]]\nname = 'a panel'\ntouch = { enabled = false }";
            after.input.devices = config(off).input.devices;
        }
        f.use_config(after);

        let waits = |f: &Fixture, id| f.state().touch_report(id).expect("a screen").waits;
        assert!(!waits(&f, other));
        assert!(waits(&f, PANEL) || !in_use);
        let mut hand = Hand::new(other);
        let mut swipes = |f: &mut Fixture| {
            hand.does(f, &three(500.0, FingerAction::Down));
            hand.does(f, &three(440.0, FingerAction::Motion));
            for slot in 0..3 {
                hand.up(f, slot);
            }
            let programs = f.backend().programs.iter();
            programs.map(|p| format!("{p:?}")).collect::<Vec<_>>()
        };
        let programs = swipes(&mut f);
        assert_eq!(programs.len(), 1, "in use: {in_use}: {programs:?}");
        assert!(programs[0].contains("after"), "in use: {in_use}");
        rests.up(&mut f, 0);
        assert_eq!(swipes(&mut f).len(), 2, "in use: {in_use}");
        assert_at_rest(&f);
    }
}

/// A screen that is plugged in as the policy is awaited: the finger on it is somebody's.
#[test]
fn a_finger_on_a_screen_added_in_a_wait_is_its_clients() {
    let mut f = Fixture::new().expect("a fixture");
    let (mut client, _) = {
        // The seat has fingers, for the client to take them.
        plug(&mut f, touch_screen(DeviceId(6), "another"));
        aware(&mut f)
    };
    let awaited = f.state_mut().policy.pretend_awaiting();
    plug(&mut f, touch_screen(PANEL, "a panel"));
    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 0, 10.0, 10.0);
    hand.up(&mut f, 0);
    answered(&mut f, awaited);
    let said = fingers(&mut f, &mut client);
    assert!(
        matches!(said[..], [Down(0, ..), Frame, Up(0), Frame]),
        "{said:?}"
    );
    assert_at_rest(&f);
}

#[test]
fn a_screen_taken_out_of_use_ends_its_gesture() {
    let (mut f, _client, _) = with_panel();
    f.use_config(swipe_up(240, "a-program"));
    let mut hand = Hand::new(PANEL);
    hand.does(&mut f, &three(700.0, FingerAction::Down));
    for y in [600.0, 500.0, 400.0] {
        hand.does(&mut f, &three(y, FingerAction::Motion));
    }
    f.use_config(config("[input.touch]\nenabled = false"));
    assert!(f.state().input.gesture.is_none());
    for slot in 0..3 {
        hand.up(&mut f, slot);
    }
    assert_eq!(f.backend().programs.len(), 0);
    assert_at_rest(&f);
}
