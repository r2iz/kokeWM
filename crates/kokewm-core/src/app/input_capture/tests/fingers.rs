// SPDX-License-Identifier: GPL-3.0-or-later
//! Touch screens (ADR-050) while the input goes to another machine: the capture has none.

use super::*;
use crate::input::touch::{FingerAction, FingerChange, TouchFrame};
use crate::input::{DeviceId, DeviceInfo};
use crate::testkit::client::TouchSaid;

const PANEL: DeviceId = DeviceId(5);

impl Desk {
    /// The desk with a touch screen, which its window's client takes.
    fn with_panel() -> Self {
        let mut desk = Self::new();
        let info = DeviceInfo {
            touch: true,
            ..DeviceInfo::new(PANEL, "a panel")
        };
        desk.fixture.inject(InputEvent::DeviceAdded(info));
        desk.app.take_touch().expect("the fingers");
        desk.touched();
        desk
    }

    /// The finger of the panel's first slot does `action`.
    fn finger(&mut self, action: FingerAction) {
        self.fixture.inject(InputEvent::Touch(TouchFrame {
            screen: PANEL,
            changes: vec![FingerChange { slot: 0, action }],
            time_us: 1_000_000,
        }));
    }

    /// Over the window.
    fn on_the_window(&self) -> [f64; 2] {
        [10.0 / f64::from(self.size.0), 10.0 / f64::from(self.size.1)]
    }

    fn touched(&mut self) -> Vec<TouchSaid> {
        self.fixture.roundtrip(&mut self.app).expect("settled");
        self.app.take_touch_events()
    }
}

#[test]
fn a_finger_that_is_down_holds_a_capture_back() {
    let mut desk = Desk::with_panel();
    let there = desk.on_the_window();
    desk.finger(FingerAction::Down(there));
    desk.cross(1.0);
    assert!(!desk.captured());
    desk.finger(FingerAction::Up);
    desk.cross(1.0);
    assert!(desk.captured());
}

/// What touches while the input is away is nobody's, also once it is back.
#[test]
fn a_finger_that_came_down_during_a_capture_is_none_after_it() {
    let mut desk = Desk::with_panel();
    desk.cross(1.0);
    desk.received();
    desk.touched();
    let there = desk.on_the_window();
    desk.finger(FingerAction::Down(there));
    desk.finger(FingerAction::Motion([0.5, 0.5]));
    assert_eq!(desk.received(), []);
    desk.ask(CaptureRequest::Close(ID));
    desk.finger(FingerAction::Motion(there));
    desk.finger(FingerAction::Up);
    assert_eq!(desk.touched(), []);
    desk.finger(FingerAction::Down(there));
    desk.finger(FingerAction::Up);
    assert_eq!(desk.touched().len(), 4);
}
