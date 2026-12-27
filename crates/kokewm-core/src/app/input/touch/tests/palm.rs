// SPDX-License-Identifier: GPL-3.0-or-later
//! The hand that holds a pen rests on the pen's display: its touches are no fingers.

use smithay::backend::input::{TabletToolCapabilities, TabletToolDescriptor, TabletToolType};

use super::TouchSaid::{Cancel, Down};
use super::*;
use crate::config::parse;
use crate::input::tablet::{TabletInfo, ToolAction, ToolAxes, ToolEvent};
use crate::testkit::client::ToolSaid;

const TABLET: DeviceId = DeviceId(7);

fn tablet(display: bool) -> DeviceInfo {
    let syspath = None;
    DeviceInfo {
        tablet: Some(TabletInfo { display, syspath }),
        ..DeviceInfo::new(TABLET, "a pen display")
    }
}

/// The pen does `action` at (`x`, `y`) of the output.
fn pen(f: &mut Fixture, action: ToolAction, x: f64, y: f64) {
    f.inject(InputEvent::Tablet(Box::new(ToolEvent {
        tablet: TABLET,
        tool: TabletToolDescriptor {
            tool_type: TabletToolType::Pen,
            hardware_serial: 0xabcd,
            hardware_id_wacom: 0x802,
            capabilities: TabletToolCapabilities::all(),
        },
        action,
        at: at(x, y),
        delta: [0.0, 0.0],
        axes: ToolAxes::default(),
        wheel: (0.0, 0),
        time_us: 1,
    })));
}

fn downs(said: &[TouchSaid]) -> usize {
    said.iter().filter(|said| matches!(said, Down(..))).count()
}

#[test]
fn no_finger_comes_down_beside_the_pen() {
    let (mut f, mut client, _) = with_panel();
    client.take_tablets().expect("the tablets");
    plug(&mut f, tablet(true));
    f.roundtrip(&mut client).expect("a roundtrip");
    pen(&mut f, ToolAction::ProximityIn, 30.0, 30.0);
    client.take_tool_events();
    let mut palm = Hand::new(PANEL);
    palm.down(&mut f, 0, 10.0, 10.0);
    pen(&mut f, ToolAction::Tip(true), 30.0, 30.0);
    pen(&mut f, ToolAction::Axis, 40.0, 30.0);
    palm.moves(&mut f, 0, 12.0, 10.0);
    pen(&mut f, ToolAction::Tip(false), 40.0, 30.0);
    assert_eq!(told(&mut f, &mut client), (vec![], vec![]));
    let drew = client.take_tool_events();
    assert!(
        drew.iter().any(|(_, said)| *said == ToolSaid::Down),
        "{drew:?}"
    );
    // It stays a palm when the pen goes, until it goes too.
    pen(&mut f, ToolAction::ProximityOut, 40.0, 30.0);
    palm.moves(&mut f, 0, 14.0, 10.0);
    palm.up(&mut f, 0);
    assert_eq!(fingers(&mut f, &mut client), []);
    palm.down(&mut f, 0, 10.0, 10.0);
    palm.up(&mut f, 0);
    assert_eq!(downs(&fingers(&mut f, &mut client)), 1);
    assert_at_rest(&f);
}

/// The palm often comes down first.
#[test]
fn the_pen_that_comes_takes_the_fingers_back() {
    let (mut f, mut client, _) = with_panel();
    plug(&mut f, tablet(true));
    let mut palm = Hand::new(PANEL);
    palm.down(&mut f, 0, 10.0, 10.0);
    pen(&mut f, ToolAction::ProximityIn, 700.0, 500.0);
    let said = fingers(&mut f, &mut client);
    assert_eq!((downs(&said), said.last()), (1, Some(&Cancel)), "{said:?}");
    pen(&mut f, ToolAction::ProximityOut, 700.0, 500.0);
    palm.moves(&mut f, 0, 14.0, 10.0);
    palm.up(&mut f, 0);
    assert_eq!(fingers(&mut f, &mut client), []);
    assert_at_rest(&f);
}

#[test]
fn a_tablet_without_a_picture_or_on_another_monitor_keeps_no_finger_away() {
    let mut f = Fixture::two_outputs().expect("two outputs");
    let names: Vec<String> = (f.state().outputs.iter())
        .map(|(_, entry)| entry.output.name())
        .collect();
    let on = |tablet: &str, touch: &str| {
        let text =
            format!("[input.tablet]\noutput = '{tablet}'\n[input.touch]\noutput = '{touch}'");
        parse(&text).expect("valid")
    };
    plug(&mut f, touch_screen(PANEL, "a panel"));
    plug(&mut f, tablet(true));
    let mut hand = Hand::new(PANEL);
    let mut kept = |f: &mut Fixture| {
        pen(f, ToolAction::ProximityIn, 30.0, 30.0);
        hand.down(f, 0, 640.0, 400.0);
        let kept = !f.state().input.touches.touches();
        hand.up(f, 0);
        pen(f, ToolAction::ProximityOut, 30.0, 30.0);
        kept
    };
    f.state_mut().use_config(on(&names[0], &names[1]));
    assert!(!kept(&mut f), "another monitor");
    f.state_mut().use_config(on(&names[1], &names[1]));
    assert!(kept(&mut f), "the same one");
    f.state_mut().use_config(on("layout", &names[1]));
    assert!(kept(&mut f), "every monitor");
    unplug(&mut f, TABLET);
    plug(&mut f, tablet(false));
    assert!(!kept(&mut f), "no picture under the pen");
}

/// Fingers that stand in for a mouse do nothing more once a pen draws elsewhere, neither to
/// the pointer it leads nor to what is under it.
#[test]
fn fingers_in_a_mouses_stead_do_nothing_beside_a_pen_that_draws() {
    for two in [false, true] {
        let mut f = Fixture::new().expect("a fixture");
        plug(&mut f, touch_screen(PANEL, "a panel"));
        plug(&mut f, tablet(false));
        let mut client = f.connect().expect("a client");
        f.map_toplevel(&mut client).expect("a window");
        let id = window_ids(&f)[0];
        place_window(&mut f, id, 0.0, 0.0);
        let mut hand = Hand::new(PANEL);
        hand.down(&mut f, 0, 10.0, 10.0);
        if two {
            hand.down(&mut f, 1, 40.0, 10.0);
        }
        pen(&mut f, ToolAction::ProximityIn, 30.0, 40.0);
        pen(&mut f, ToolAction::Tip(true), 30.0, 40.0);
        told(&mut f, &mut client);
        hand.moves(&mut f, 0, 10.0, 50.0);
        assert_eq!(f.state().pointer_location(), Point::new(30.0, 40.0));
        assert_eq!(told(&mut f, &mut client), (vec![], vec![]), "{two}");
        pen(&mut f, ToolAction::Tip(false), 30.0, 40.0);
        pen(&mut f, ToolAction::ProximityOut, 30.0, 40.0);
        hand.up(&mut f, 0);
        if two {
            hand.up(&mut f, 1);
        }
        f.pointer_at(20.0, 20.0);
        assert!(!f.state().cursor.is_touched(), "the mouse has its cursor");
        assert_at_rest(&f);
    }
}
