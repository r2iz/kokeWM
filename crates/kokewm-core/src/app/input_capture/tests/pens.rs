// SPDX-License-Identifier: GPL-3.0-or-later
//! Drawing tablets (ADR-043) while the input goes to another machine: the capture has none.

use smithay::backend::input::{TabletToolCapabilities, TabletToolDescriptor, TabletToolType};

use super::*;
use crate::input::tablet::{TabletInfo, ToolAction, ToolAxes, ToolEvent};
use crate::input::{DeviceId, DeviceInfo};
use crate::testkit::client::ToolSaid;
use crate::testkit::input_codes::BTN_STYLUS;

const TABLET: DeviceId = DeviceId(7);

impl Desk {
    /// The desk with a tablet, which its window's client takes.
    fn with_tablet() -> Self {
        let mut desk = Self::new();
        desk.fixture.inject(InputEvent::DeviceAdded(DeviceInfo {
            id: TABLET,
            name: "a tablet".into(),
            keyboard: false,
            pointer: false,
            touchpad: false,
            tablet: Some(TabletInfo::default()),
        }));
        desk.app.take_tablets().expect("the tablets");
        desk.said();
        desk
    }

    /// The pen does `action` over the window.
    fn pen(&mut self, action: ToolAction) {
        self.fixture.inject(InputEvent::Tablet(Box::new(ToolEvent {
            tablet: TABLET,
            tool: TabletToolDescriptor {
                tool_type: TabletToolType::Pen,
                hardware_serial: 1,
                hardware_id_wacom: 0x802,
                capabilities: TabletToolCapabilities::all(),
            },
            action,
            at: [10.0 / f64::from(self.size.0), 10.0 / f64::from(self.size.1)],
            delta: [0.0, 0.0],
            axes: ToolAxes::default(),
            wheel: (0.0, 0),
            time_us: 1_000_000,
        })));
    }

    /// Whether the window's client was told since that a tool came and that it went.
    fn said(&mut self) -> (bool, bool) {
        self.fixture.roundtrip(&mut self.app).expect("settled");
        let said = self.app.take_tool_events();
        let any = |is: fn(&ToolSaid) -> bool| said.iter().any(|(_, said)| is(said));
        (
            any(|said| matches!(said, ToolSaid::ProximityIn(..))),
            any(|said| matches!(said, ToolSaid::ProximityOut)),
        )
    }
}

/// A pen that hovers leaves its client as the input goes, does nothing until it is back, and
/// comes again with its next event.
#[test]
fn a_pen_leaves_its_client_when_the_input_goes() {
    let mut desk = Desk::with_tablet();
    desk.pen(ToolAction::ProximityIn);
    assert_eq!(desk.said(), (true, false));
    desk.cross(1.0);
    assert!(desk.captured());
    assert_eq!(desk.said(), (false, true));

    desk.received();
    desk.pen(ToolAction::Axis);
    desk.pen(ToolAction::Tip(true));
    desk.pen(ToolAction::Tip(false));
    assert_eq!(desk.said(), (false, false));
    assert_eq!(desk.received(), []);

    desk.ask(CaptureRequest::Close(ID));
    desk.pen(ToolAction::Axis);
    assert_eq!(desk.said(), (true, false));
}

/// A pen that holds a button, though it presses none of the pointer's, keeps the input here.
#[test]
fn a_pens_button_holds_a_capture_back() {
    let mut desk = Desk::with_tablet();
    let config = crate::config::parse("[input.tablet]\nbuttons = ['none', 'none', 'none']\n");
    (desk.fixture.state_mut()).use_config(config.expect("valid"));
    desk.pen(ToolAction::ProximityIn);
    desk.pen(ToolAction::Button(BTN_STYLUS, true));
    desk.cross(1.0);
    assert!(!desk.captured());
    desk.pen(ToolAction::Button(BTN_STYLUS, false));
    desk.cross(1.0);
    assert!(desk.captured());
}
