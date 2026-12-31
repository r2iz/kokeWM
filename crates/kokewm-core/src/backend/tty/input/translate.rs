// SPDX-License-Identifier: GPL-3.0-or-later
//! libinput's events, as Smithay's input backend hands them over, as kokeWM's own
//! [`InputEvent`]s (m2-plan 3.1, 4.10). Pure: generic over Smithay's [`InputBackend`], so
//! that the tests translate a fake backend's events.
//!
//! - A key or a button is translated on the seat's first press and its last release
//!   (libinput's seat counts): two keyboards that hold the same key, or two pointers that
//!   hold the same button, make one press and one release. libinput counts the buttons of the
//!   tablets' tools with a mouse's: they are taken off, for the two to go down and up apart.
//! - Relative motion keeps libinput's accelerated and unaccelerated deltas, which are in
//!   logical pixels; an absolute position (a tablet as a pointer, a virtual machine's
//!   pointer) spans the [`AbsoluteSpace`] the app gives (the whole layout of the outputs, on
//!   the TTY), and is dropped without one.
//! - A scroll carries its value per axis and, from a wheel, its clicks times 120; a
//!   finger's (or a continuous device's) scroll of 0 stops that axis (kinetic scrolling).
//! - The devices get ids as they are added (never reused), which [`Translator`] keeps with
//!   what each can do until it is removed.
//! - A drawing tablet's tool keeps its place as fractions of the tablet, and every axis it has
//!   (the app lays the tablet onto the desktop: `input::tablet`). libinput's seat counts are
//!   not looked at: two tools may hold the same button.
//! - What the fingers on a touch screen do up to its next frame is one event. Their places are
//!   fractions of the screen as well.

use koke_geom::{OutputLogical, Point, Rect};
use smithay::backend::input::{
    AbsolutePositionEvent, ButtonState, Device, DeviceCapability, Event, GestureBeginEvent,
    GestureEndEvent, GesturePinchUpdateEvent, GestureSwipeUpdateEvent, InputBackend,
    InputEvent as BackendEvent, KeyState, KeyboardKeyEvent, PointerButtonEvent, PointerMotionEvent,
    ProximityState, Switch as BackendSwitch, SwitchState, SwitchToggleEvent, TabletToolButtonEvent,
    TabletToolCapabilities, TabletToolEvent, TabletToolProximityEvent, TabletToolTipEvent,
    TabletToolTipState, TouchEvent,
};

use super::configure::HasDefaults;
use super::hardware::HardwareDevice;
use crate::input::device::DeviceSettings;
use crate::input::switch::{Switch, SwitchTurned};
use crate::input::tablet::{TabletInfo, ToolAction, ToolAxes, ToolEvent};
use crate::input::touch::{FingerAction, FingerChange, TouchFrame};
use crate::input::{
    AxisFrame, DeviceId, DeviceInfo, GestureEvent, InputEvent, KeySource, OutputId,
};

/// Where absolute positions go: the device's whole area spans `area`, which is relative to
/// `output`'s origin (it may reach past that output: the layout of every output).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct AbsoluteSpace {
    pub(crate) output: OutputId,
    pub(crate) area: Rect<i32, OutputLogical>,
}

/// A pointer button's event that knows how many devices of the seat hold its button after
/// it (libinput's seat button count, which Smithay's event does not carry).
pub(crate) trait SeatButtonCount {
    /// The devices of the seat that hold the event's button after it.
    fn seat_count(&self) -> u32;
}

/// One device while it is plugged in.
#[derive(Debug)]
struct Plugged<D> {
    device: D,
    info: DeviceInfo,
    /// What it is set to by itself.
    defaults: DeviceSettings,
}

/// Translates a backend's input events, and knows its devices by the ids it gave them.
#[derive(Debug)]
pub(super) struct Translator<D> {
    devices: Vec<Plugged<D>>,
    /// The buttons down on the tablets' tools, one for each tool that holds it.
    tools_hold: Vec<(DeviceId, u32)>,
    /// What the fingers did on each touch screen since its last frame.
    fingers: Vec<(DeviceId, FingerChange)>,
    /// The id the next device gets.
    next: u64,
}

impl<D> Default for Translator<D> {
    fn default() -> Self {
        Self {
            devices: Vec::new(),
            tools_hold: Vec::new(),
            fingers: Vec::new(),
            next: 0,
        }
    }
}

impl<D: Device + HasDefaults + HardwareDevice> Translator<D> {
    /// `event` as kokeWM's event, if kokeWM takes it; absolute positions span `absolute`.
    pub(crate) fn translate<B: InputBackend<Device = D>>(
        &mut self,
        event: BackendEvent<B>,
        absolute: Option<AbsoluteSpace>,
    ) -> Option<InputEvent>
    where
        B::PointerButtonEvent: SeatButtonCount,
    {
        Some(match event {
            BackendEvent::DeviceAdded { device } => InputEvent::DeviceAdded(self.added(device)),
            BackendEvent::DeviceRemoved { device } => {
                InputEvent::DeviceRemoved(self.removed(&device)?)
            }
            BackendEvent::Keyboard { event } => {
                let pressed = event.state() == KeyState::Pressed;
                // The seat holds the key on 1 keyboard after its first press, and on none
                // after its last release.
                if event.count() != u32::from(pressed) {
                    return None;
                }
                InputEvent::Key {
                    code: event.key_code(),
                    pressed,
                    time_us: event.time().micros(),
                    source: KeySource::Physical,
                }
            }
            BackendEvent::PointerMotion { event } => InputEvent::PointerMotion {
                delta: Point::new(event.delta_x(), event.delta_y()),
                unaccel: Point::new(event.delta_x_unaccel(), event.delta_y_unaccel()),
                time_us: event.time().micros(),
            },
            BackendEvent::PointerMotionAbsolute { event } => {
                let AbsoluteSpace { output, area } = absolute?;
                InputEvent::PointerMotionAbsolute {
                    output,
                    at: Point::new(
                        f64::from(area.left()) + event.x_transformed(area.width()),
                        f64::from(area.top()) + event.y_transformed(area.height()),
                    ),
                    time_us: event.time().micros(),
                }
            }
            BackendEvent::PointerButton { event } => {
                let pressed = event.state() == ButtonState::Pressed;
                // As for the keys: 1 device holds the button after the seat's first press,
                // none after its last release.
                let button = event.button_code();
                let tools = (self.tools_hold.iter()).filter(|(_, held)| *held == button);
                let tools = u32::try_from(tools.count()).unwrap_or(u32::MAX);
                if event.seat_count().saturating_sub(tools) != u32::from(pressed) {
                    return None;
                }
                InputEvent::PointerButton {
                    button: event.button_code(),
                    pressed,
                    time_us: event.time().micros(),
                }
            }
            BackendEvent::PointerAxis { event } => {
                InputEvent::PointerAxis(AxisFrame::from_event(&event, event.time().micros()))
            }
            BackendEvent::GestureSwipeBegin { event } => InputEvent::DeviceGesture(
                self.device_id(&event.device())?,
                GestureEvent::SwipeBegin {
                    fingers: event.fingers(),
                    time_us: event.time().micros(),
                },
            ),
            BackendEvent::GestureSwipeUpdate { event } => InputEvent::DeviceGesture(
                self.device_id(&event.device())?,
                GestureEvent::SwipeUpdate {
                    delta: Point::new(event.delta_x(), event.delta_y()),
                    time_us: event.time().micros(),
                },
            ),
            BackendEvent::GestureSwipeEnd { event } => InputEvent::DeviceGesture(
                self.device_id(&event.device())?,
                GestureEvent::SwipeEnd {
                    cancelled: event.cancelled(),
                    time_us: event.time().micros(),
                },
            ),
            BackendEvent::GesturePinchBegin { event } => InputEvent::DeviceGesture(
                self.device_id(&event.device())?,
                GestureEvent::PinchBegin {
                    fingers: event.fingers(),
                    time_us: event.time().micros(),
                },
            ),
            BackendEvent::GesturePinchUpdate { event } => InputEvent::DeviceGesture(
                self.device_id(&event.device())?,
                GestureEvent::PinchUpdate {
                    delta: Point::new(event.delta_x(), event.delta_y()),
                    scale: event.scale(),
                    rotation: event.rotation(),
                    time_us: event.time().micros(),
                },
            ),
            BackendEvent::GesturePinchEnd { event } => InputEvent::DeviceGesture(
                self.device_id(&event.device())?,
                GestureEvent::PinchEnd {
                    cancelled: event.cancelled(),
                    time_us: event.time().micros(),
                },
            ),
            BackendEvent::GestureHoldBegin { event } => InputEvent::DeviceGesture(
                self.device_id(&event.device())?,
                GestureEvent::HoldBegin {
                    fingers: event.fingers(),
                    time_us: event.time().micros(),
                },
            ),
            BackendEvent::GestureHoldEnd { event } => InputEvent::DeviceGesture(
                self.device_id(&event.device())?,
                GestureEvent::HoldEnd {
                    cancelled: event.cancelled(),
                    time_us: event.time().micros(),
                },
            ),
            BackendEvent::TabletToolProximity { event } => {
                let action = match event.state() {
                    ProximityState::In => ToolAction::ProximityIn,
                    ProximityState::Out => ToolAction::ProximityOut,
                };
                self.tool_event(&event, action)?
            }
            BackendEvent::TabletToolAxis { event } => self.tool_event(&event, ToolAction::Axis)?,
            BackendEvent::TabletToolTip { event } => {
                let down = event.tip_state() == TabletToolTipState::Down;
                self.tool_event(&event, ToolAction::Tip(down))?
            }
            BackendEvent::TabletToolButton { event } => {
                let pressed = event.button_state() == ButtonState::Pressed;
                let held = (self.device_id(&event.device())?, event.button());
                if pressed {
                    self.tools_hold.push(held);
                } else if let Some(at) = self.tools_hold.iter().position(|other| *other == held) {
                    self.tools_hold.swap_remove(at);
                }
                self.tool_event(&event, ToolAction::Button(event.button(), pressed))?
            }
            BackendEvent::TouchDown { event } => {
                let at = [event.x_transformed(1), event.y_transformed(1)];
                return self.finger(&event, FingerAction::Down(at));
            }
            BackendEvent::TouchMotion { event } => {
                let at = [event.x_transformed(1), event.y_transformed(1)];
                return self.finger(&event, FingerAction::Motion(at));
            }
            BackendEvent::TouchUp { event } => return self.finger(&event, FingerAction::Up),
            BackendEvent::TouchCancel { event } => {
                return self.finger(&event, FingerAction::Cancel);
            }
            BackendEvent::TouchFrame { event } => {
                let screen = self.device_id(&event.device())?;
                let told = self.fingers.extract_if(.., |(of, _)| *of == screen);
                let changes: Vec<_> = told.map(|(_, change)| change).collect();
                if changes.is_empty() {
                    return None;
                }
                InputEvent::Touch(TouchFrame {
                    screen,
                    changes,
                    time_us: event.time().micros(),
                })
            }
            BackendEvent::SwitchToggle { event } => InputEvent::Switch(SwitchTurned {
                device: self.device_id(&event.device())?,
                switch: match event.switch()? {
                    BackendSwitch::Lid => Switch::Lid,
                    BackendSwitch::TabletMode => Switch::TabletMode,
                    _ => return None,
                },
                on: event.state() == SwitchState::On,
            }),
            BackendEvent::Special(_) => return None,
        })
    }

    /// Keeps what a finger did in `event` for its screen's next frame.
    fn finger<B: InputBackend<Device = D>>(
        &mut self,
        event: &impl TouchEvent<B>,
        action: FingerAction,
    ) -> Option<InputEvent> {
        let screen = self.device_id(&event.device())?;
        let slot = event.slot().into();
        self.fingers.push((screen, FingerChange { slot, action }));
        None
    }

    /// `event` of a tablet's tool, which did `action`; none of a device that is not plugged in.
    fn tool_event<B: InputBackend<Device = D>>(
        &self,
        event: &impl TabletToolEvent<B>,
        action: ToolAction,
    ) -> Option<InputEvent> {
        let tool = event.tool();
        let has = |capability| tool.capabilities.contains(capability);
        Some(InputEvent::Tablet(Box::new(ToolEvent {
            tablet: self.device_id(&event.device())?,
            action,
            at: [event.x_transformed(1), event.y_transformed(1)],
            delta: [event.delta_x(), event.delta_y()],
            axes: ToolAxes {
                pressure: has(TabletToolCapabilities::PRESSURE).then(|| event.pressure()),
                distance: has(TabletToolCapabilities::DISTANCE).then(|| event.distance()),
                tilt: has(TabletToolCapabilities::TILT).then(|| [event.tilt_x(), event.tilt_y()]),
                rotation: has(TabletToolCapabilities::ROTATION).then(|| event.rotation()),
                slider: has(TabletToolCapabilities::SLIDER).then(|| event.slider_position()),
            },
            // libinput repeats the last turn on the proximity and the buttons that follow it.
            wheel: if has(TabletToolCapabilities::WHEEL)
                && event.wheel_has_changed()
                && matches!(action, ToolAction::Axis | ToolAction::Tip(_))
            {
                (event.wheel_delta(), event.wheel_delta_discrete())
            } else {
                (0.0, 0)
            },
            time_us: event.time().micros(),
            tool,
        })))
    }

    fn device_id(&self, device: &D) -> Option<DeviceId> {
        self.devices
            .iter()
            .find(|plugged| &plugged.device == device)
            .map(|plugged| plugged.info.id)
    }

    /// Gives `device` the next id, and keeps it with what it can do.
    fn added(&mut self, device: D) -> DeviceInfo {
        let id = DeviceId(self.next);
        self.next += 1;
        let pointer = device.has_capability(DeviceCapability::Pointer);
        let tablet = device.has_capability(DeviceCapability::TabletTool);
        let info = DeviceInfo {
            // Smithay gives the product first.
            usb_id: device.usb_id().map(|(product, vendor)| (vendor, product)),
            integration: device.integration(),
            size_mm: device.size_mm(),
            keyboard: device.has_capability(DeviceCapability::Keyboard),
            pointer,
            touchpad: pointer
                && (device.has_capability(DeviceCapability::Gesture) || device.supports_tapping()),
            touch: device.has_capability(DeviceCapability::Touch),
            pad: device.has_capability(DeviceCapability::TabletPad),
            lid: device.has_switch(Switch::Lid),
            tablet_mode: device.has_switch(Switch::TabletMode),
            tablet: tablet.then(|| TabletInfo {
                display: device.is_display(),
                syspath: device.syspath(),
            }),
            ..DeviceInfo::new(id, &device.name())
        };
        self.devices.push(Plugged {
            defaults: device.defaults(&info),
            device,
            info: info.clone(),
        });
        info
    }

    /// Forgets `device`; its id, if it was plugged in.
    fn removed(&mut self, device: &D) -> Option<DeviceId> {
        let at = self
            .devices
            .iter()
            .position(|plugged| plugged.device == *device)?;
        let id = self.devices.remove(at).info.id;
        self.tools_hold.retain(|(tablet, _)| *tablet != id);
        self.fingers.retain(|(screen, _)| *screen != id);
        Some(id)
    }

    /// Device `id`, while it is plugged in.
    pub(super) fn device_mut(&mut self, id: DeviceId) -> Option<(&mut D, &DeviceSettings)> {
        self.devices
            .iter_mut()
            .find(|plugged| plugged.info.id == id)
            .map(|plugged| (&mut plugged.device, &plugged.defaults))
    }

    /// The devices plugged in, with what each can do, in the order they were added.
    pub(super) fn devices_mut(&mut self) -> impl Iterator<Item = (&DeviceInfo, &mut D)> {
        (self.devices.iter_mut()).map(|plugged| (&plugged.info, &mut plugged.device))
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use koke_geom::{OutputLogical, Point, Rect, Size};
    use smithay::backend::input::{
        AbsolutePositionEvent, Axis, AxisRelativeDirection, AxisSource as SmithayAxisSource,
        ButtonState, Device, DeviceCapability, Event, GestureBeginEvent, GestureEndEvent,
        GestureHoldBeginEvent, GestureHoldEndEvent, GesturePinchBeginEvent, GesturePinchEndEvent,
        GesturePinchUpdateEvent, GestureSwipeBeginEvent, GestureSwipeEndEvent,
        GestureSwipeUpdateEvent, InputBackend, InputEvent as BackendEvent, InputTime, KeyState,
        KeyboardKeyEvent, Keycode, PointerAxisEvent, PointerButtonEvent,
        PointerMotionAbsoluteEvent, PointerMotionEvent, ProximityState, Switch as BackendSwitch,
        SwitchState, SwitchToggleEvent, TabletToolAxisEvent, TabletToolButtonEvent,
        TabletToolCapabilities, TabletToolDescriptor, TabletToolEvent, TabletToolProximityEvent,
        TabletToolTipEvent, TabletToolTipState, TabletToolType, TouchCancelEvent, TouchDownEvent,
        TouchEvent, TouchFrameEvent, TouchMotionEvent, TouchSlot, TouchUpEvent,
    };

    use super::{AbsoluteSpace, SeatButtonCount, Translator};
    use crate::backend::tty::input::configure::touchpad_defaults;
    use crate::input::device::{Calibration, DeviceSettings};
    use crate::input::switch::{Switch, SwitchTurned};
    use crate::input::tablet::{TabletInfo, ToolAction, ToolAxes, ToolEvent};
    use crate::input::touch::{FingerAction, FingerChange, TouchFrame};
    use crate::input::{
        AxisFrame, AxisSource, DeviceId, DeviceInfo, GestureEvent, InputEvent, Integration,
        KeySource, OutputId,
    };

    /// A device of the fake backend: its name and what it can do.
    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    struct FakeDevice {
        name: &'static str,
        capabilities: Vec<FakeCapability>,
    }

    /// `DeviceCapability` is not `Hash`: the capabilities the tests give a device.
    #[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
    enum FakeCapability {
        Keyboard,
        Pointer,
        Gesture,
        Tap,
        TabletTool,
        Lid,
        Touch,
    }

    impl super::HasDefaults for FakeDevice {
        fn supports_tapping(&self) -> bool {
            self.capabilities.contains(&FakeCapability::Tap)
        }

        fn defaults(&self, info: &DeviceInfo) -> DeviceSettings {
            if info.touchpad {
                return touchpad_defaults();
            }
            DeviceSettings {
                calibration: info.tablet.as_ref().map(|_| Calibration::NONE),
                ..DeviceSettings::default()
            }
        }
    }

    impl super::HardwareDevice for FakeDevice {
        fn size_mm(&self) -> Option<[f64; 2]> {
            Some([224.0, 148.0])
        }

        fn integration(&self) -> Integration {
            Integration::External
        }

        fn is_display(&self) -> bool {
            false
        }

        fn has_switch(&self, switch: Switch) -> bool {
            switch == Switch::Lid && self.capabilities.contains(&FakeCapability::Lid)
        }
    }

    impl Device for FakeDevice {
        fn id(&self) -> String {
            self.name.into()
        }

        fn name(&self) -> String {
            self.name.into()
        }

        fn has_capability(&self, capability: DeviceCapability) -> bool {
            self.capabilities.iter().any(|c| {
                matches!(
                    (c, capability),
                    (FakeCapability::Keyboard, DeviceCapability::Keyboard)
                        | (FakeCapability::Pointer, DeviceCapability::Pointer)
                        | (FakeCapability::Gesture, DeviceCapability::Gesture)
                        | (FakeCapability::TabletTool, DeviceCapability::TabletTool)
                        | (FakeCapability::Touch, DeviceCapability::Touch)
                )
            })
        }

        fn usb_id(&self) -> Option<(u32, u32)> {
            // The product, then the vendor, as libinput's devices give them to Smithay.
            Some((0x0374, 0x056a))
        }

        fn syspath(&self) -> Option<PathBuf> {
            None
        }
    }

    fn keyboard() -> FakeDevice {
        FakeDevice {
            name: "a keyboard",
            capabilities: vec![FakeCapability::Keyboard],
        }
    }

    fn mouse() -> FakeDevice {
        FakeDevice {
            name: "a mouse",
            capabilities: vec![FakeCapability::Pointer],
        }
    }

    fn touchpad() -> FakeDevice {
        FakeDevice {
            name: "a touchpad",
            capabilities: vec![FakeCapability::Pointer, FakeCapability::Gesture],
        }
    }

    fn tablet() -> FakeDevice {
        FakeDevice {
            name: "a tablet",
            capabilities: vec![FakeCapability::TabletTool],
        }
    }

    fn lid() -> FakeDevice {
        FakeDevice {
            name: "a lid",
            capabilities: vec![FakeCapability::Lid],
        }
    }

    fn touch_screen(name: &'static str) -> FakeDevice {
        FakeDevice {
            name,
            capabilities: vec![FakeCapability::Touch],
        }
    }

    /// The fake backend: the events the tests make, of `FakeDevice`s.
    #[derive(Debug)]
    struct Fake;

    /// Each fake event's time.
    const TIME_US: u64 = 123_456;

    macro_rules! fake_event {
        ($name:ident { $($field:ident: $ty:ty),* $(,)? }) => {
            #[derive(Debug)]
            struct $name {
                $($field: $ty,)*
            }

            impl Event<Fake> for $name {
                fn time(&self) -> InputTime {
                    InputTime::from_micros(TIME_US)
                }

                fn device(&self) -> FakeDevice {
                    keyboard()
                }
            }
        };
    }

    fake_event!(FakeKey {
        code: u32,
        pressed: bool,
        count: u32
    });
    fake_event!(FakeMotion {
        delta: (f64, f64),
        unaccel: (f64, f64)
    });
    fake_event!(FakeAbsolute {
        fraction: (f64, f64)
    });
    fake_event!(FakeButton {
        code: u32,
        pressed: bool,
        count: u32
    });
    fake_event!(FakeAxis {
        source: SmithayAxisSource,
        amount: [Option<f64>; 2],
        v120: [Option<f64>; 2],
    });
    fake_event!(FakeBegin { fingers: u32 });
    fake_event!(FakeSwipe { delta: (f64, f64) });
    fake_event!(FakePinch {
        delta: (f64, f64),
        scale: f64,
        rotation: f64
    });
    fake_event!(FakeEnd { cancelled: bool });

    /// The button of [`FakeTool`]'s events.
    const TOOLS_BUTTON: u32 = 0x14b;

    /// A tablet tool's event of any kind: `on` is in proximity, down or pressed.
    #[derive(Debug)]
    struct FakeTool {
        capabilities: TabletToolCapabilities,
        on: bool,
    }

    impl Event<Fake> for FakeTool {
        fn time(&self) -> InputTime {
            InputTime::from_micros(TIME_US)
        }

        fn device(&self) -> FakeDevice {
            tablet()
        }
    }

    impl AbsolutePositionEvent<Fake> for FakeTool {
        fn x(&self) -> f64 {
            56.0
        }

        fn y(&self) -> f64 {
            111.0
        }

        fn x_transformed(&self, width: i32) -> f64 {
            0.25 * f64::from(width)
        }

        fn y_transformed(&self, height: i32) -> f64 {
            0.75 * f64::from(height)
        }
    }

    impl TabletToolEvent<Fake> for FakeTool {
        fn tool(&self) -> TabletToolDescriptor {
            pen(self.capabilities)
        }

        fn delta_x(&self) -> f64 {
            3.0
        }

        fn delta_y(&self) -> f64 {
            -4.0
        }

        fn distance(&self) -> f64 {
            0.1
        }

        fn distance_has_changed(&self) -> bool {
            false
        }

        fn pressure(&self) -> f64 {
            0.6
        }

        fn pressure_has_changed(&self) -> bool {
            true
        }

        fn slider_position(&self) -> f64 {
            -0.5
        }

        fn slider_has_changed(&self) -> bool {
            false
        }

        fn tilt_x(&self) -> f64 {
            12.0
        }

        fn tilt_x_has_changed(&self) -> bool {
            false
        }

        fn tilt_y(&self) -> f64 {
            -7.0
        }

        fn tilt_y_has_changed(&self) -> bool {
            false
        }

        fn rotation(&self) -> f64 {
            90.0
        }

        fn rotation_has_changed(&self) -> bool {
            false
        }

        fn wheel_delta(&self) -> f64 {
            30.0
        }

        fn wheel_delta_discrete(&self) -> i32 {
            2
        }

        fn wheel_has_changed(&self) -> bool {
            self.on
        }
    }

    impl TabletToolAxisEvent<Fake> for FakeTool {}

    impl TabletToolProximityEvent<Fake> for FakeTool {
        fn state(&self) -> ProximityState {
            if self.on {
                ProximityState::In
            } else {
                ProximityState::Out
            }
        }
    }

    impl TabletToolTipEvent<Fake> for FakeTool {
        fn tip_state(&self) -> TabletToolTipState {
            if self.on {
                TabletToolTipState::Down
            } else {
                TabletToolTipState::Up
            }
        }
    }

    impl TabletToolButtonEvent<Fake> for FakeTool {
        fn button(&self) -> u32 {
            TOOLS_BUTTON
        }

        fn seat_button_count(&self) -> u32 {
            2
        }

        fn button_state(&self) -> ButtonState {
            if self.on {
                ButtonState::Pressed
            } else {
                ButtonState::Released
            }
        }
    }

    /// A touch screen's event of any kind, of the finger in `slot`.
    #[derive(Debug)]
    struct FakeTouch {
        screen: &'static str,
        slot: u32,
        fraction: (f64, f64),
    }

    impl Event<Fake> for FakeTouch {
        fn time(&self) -> InputTime {
            InputTime::from_micros(TIME_US)
        }

        fn device(&self) -> FakeDevice {
            touch_screen(self.screen)
        }
    }

    impl AbsolutePositionEvent<Fake> for FakeTouch {
        fn x(&self) -> f64 {
            self.fraction.0
        }

        fn y(&self) -> f64 {
            self.fraction.1
        }

        fn x_transformed(&self, width: i32) -> f64 {
            self.fraction.0 * f64::from(width)
        }

        fn y_transformed(&self, height: i32) -> f64 {
            self.fraction.1 * f64::from(height)
        }
    }

    impl TouchEvent<Fake> for FakeTouch {
        fn slot(&self) -> TouchSlot {
            Some(self.slot).into()
        }
    }

    impl TouchDownEvent<Fake> for FakeTouch {}
    impl TouchMotionEvent<Fake> for FakeTouch {}
    impl TouchUpEvent<Fake> for FakeTouch {}
    impl TouchCancelEvent<Fake> for FakeTouch {}
    impl TouchFrameEvent<Fake> for FakeTouch {}

    fn pen(capabilities: TabletToolCapabilities) -> TabletToolDescriptor {
        TabletToolDescriptor {
            tool_type: TabletToolType::Pen,
            hardware_serial: 0x1234,
            hardware_id_wacom: 0x802,
            capabilities,
        }
    }

    impl KeyboardKeyEvent<Fake> for FakeKey {
        fn key_code(&self) -> Keycode {
            Keycode::new(self.code + 8)
        }

        fn state(&self) -> KeyState {
            if self.pressed {
                KeyState::Pressed
            } else {
                KeyState::Released
            }
        }

        fn count(&self) -> u32 {
            self.count
        }
    }

    impl PointerMotionEvent<Fake> for FakeMotion {
        fn delta_x(&self) -> f64 {
            self.delta.0
        }

        fn delta_y(&self) -> f64 {
            self.delta.1
        }

        fn delta_x_unaccel(&self) -> f64 {
            self.unaccel.0
        }

        fn delta_y_unaccel(&self) -> f64 {
            self.unaccel.1
        }
    }

    impl AbsolutePositionEvent<Fake> for FakeAbsolute {
        fn x(&self) -> f64 {
            self.fraction.0
        }

        fn y(&self) -> f64 {
            self.fraction.1
        }

        fn x_transformed(&self, width: i32) -> f64 {
            self.fraction.0 * f64::from(width)
        }

        fn y_transformed(&self, height: i32) -> f64 {
            self.fraction.1 * f64::from(height)
        }
    }

    impl PointerMotionAbsoluteEvent<Fake> for FakeAbsolute {}

    impl PointerButtonEvent<Fake> for FakeButton {
        fn button_code(&self) -> u32 {
            self.code
        }

        fn state(&self) -> ButtonState {
            if self.pressed {
                ButtonState::Pressed
            } else {
                ButtonState::Released
            }
        }
    }

    impl SeatButtonCount for FakeButton {
        fn seat_count(&self) -> u32 {
            self.count
        }
    }

    impl PointerAxisEvent<Fake> for FakeAxis {
        fn amount(&self, axis: Axis) -> Option<f64> {
            self.amount[index(axis)]
        }

        fn amount_v120(&self, axis: Axis) -> Option<f64> {
            self.v120[index(axis)]
        }

        fn source(&self) -> SmithayAxisSource {
            self.source
        }

        fn relative_direction(&self, axis: Axis) -> AxisRelativeDirection {
            match axis {
                Axis::Horizontal => AxisRelativeDirection::Identical,
                Axis::Vertical => AxisRelativeDirection::Inverted,
            }
        }
    }

    fn index(axis: Axis) -> usize {
        match axis {
            Axis::Horizontal => 0,
            Axis::Vertical => 1,
        }
    }

    impl GestureBeginEvent<Fake> for FakeBegin {
        fn fingers(&self) -> u32 {
            self.fingers
        }
    }

    impl GestureSwipeBeginEvent<Fake> for FakeBegin {}
    impl GesturePinchBeginEvent<Fake> for FakeBegin {}
    impl GestureHoldBeginEvent<Fake> for FakeBegin {}

    impl GestureSwipeUpdateEvent<Fake> for FakeSwipe {
        fn delta_x(&self) -> f64 {
            self.delta.0
        }

        fn delta_y(&self) -> f64 {
            self.delta.1
        }
    }

    impl GesturePinchUpdateEvent<Fake> for FakePinch {
        fn delta_x(&self) -> f64 {
            self.delta.0
        }

        fn delta_y(&self) -> f64 {
            self.delta.1
        }

        fn scale(&self) -> f64 {
            self.scale
        }

        fn rotation(&self) -> f64 {
            self.rotation
        }
    }

    impl GestureEndEvent<Fake> for FakeEnd {
        fn cancelled(&self) -> bool {
            self.cancelled
        }
    }

    impl GestureSwipeEndEvent<Fake> for FakeEnd {}
    impl GesturePinchEndEvent<Fake> for FakeEnd {}
    impl GestureHoldEndEvent<Fake> for FakeEnd {}

    /// A switch of [`lid`]'s, turned.
    #[derive(Debug)]
    struct FakeToggle {
        switch: Option<BackendSwitch>,
        state: SwitchState,
    }

    impl Event<Fake> for FakeToggle {
        fn time(&self) -> InputTime {
            InputTime::from_micros(TIME_US)
        }

        fn device(&self) -> FakeDevice {
            lid()
        }
    }

    impl SwitchToggleEvent<Fake> for FakeToggle {
        fn switch(&self) -> Option<BackendSwitch> {
            self.switch
        }

        fn state(&self) -> SwitchState {
            self.state
        }
    }

    impl InputBackend for Fake {
        type Device = FakeDevice;
        type KeyboardKeyEvent = FakeKey;
        type PointerAxisEvent = FakeAxis;
        type PointerButtonEvent = FakeButton;
        type PointerMotionEvent = FakeMotion;
        type PointerMotionAbsoluteEvent = FakeAbsolute;
        type GestureSwipeBeginEvent = FakeBegin;
        type GestureSwipeUpdateEvent = FakeSwipe;
        type GestureSwipeEndEvent = FakeEnd;
        type GesturePinchBeginEvent = FakeBegin;
        type GesturePinchUpdateEvent = FakePinch;
        type GesturePinchEndEvent = FakeEnd;
        type GestureHoldBeginEvent = FakeBegin;
        type GestureHoldEndEvent = FakeEnd;
        type TouchDownEvent = FakeTouch;
        type TouchUpEvent = FakeTouch;
        type TouchMotionEvent = FakeTouch;
        type TouchCancelEvent = FakeTouch;
        type TouchFrameEvent = FakeTouch;
        type TabletToolAxisEvent = FakeTool;
        type TabletToolProximityEvent = FakeTool;
        type TabletToolTipEvent = FakeTool;
        type TabletToolButtonEvent = FakeTool;
        type SwitchToggleEvent = FakeToggle;
        type SpecialEvent = ();
    }

    const OUTPUT: OutputId = OutputId(7);

    fn space() -> AbsoluteSpace {
        AbsoluteSpace {
            output: OUTPUT,
            area: Rect::from_size(Size::new(1280, 720).expect("a size")),
        }
    }

    /// `event` translated by a translator without devices, with the absolute space.
    fn translated(event: BackendEvent<Fake>) -> Option<InputEvent> {
        Translator::<FakeDevice>::default().translate(event, Some(space()))
    }

    fn key(code: u32, pressed: bool, count: u32) -> BackendEvent<Fake> {
        BackendEvent::Keyboard {
            event: FakeKey {
                code,
                pressed,
                count,
            },
        }
    }

    fn axis(
        source: SmithayAxisSource,
        amount: [Option<f64>; 2],
        v120: [Option<f64>; 2],
    ) -> BackendEvent<Fake> {
        BackendEvent::PointerAxis {
            event: FakeAxis {
                source,
                amount,
                v120,
            },
        }
    }

    fn frame(
        source: AxisSource,
        value: [f64; 2],
        v120: [i32; 2],
        stop: [bool; 2],
    ) -> Option<InputEvent> {
        Some(InputEvent::PointerAxis(AxisFrame {
            source,
            relative_direction: [
                AxisRelativeDirection::Identical,
                AxisRelativeDirection::Inverted,
            ],
            value,
            v120,
            stop,
            time_us: TIME_US,
        }))
    }

    #[test]
    fn a_key_is_its_xkb_keycode_on_the_seats_first_press_and_last_release() {
        let physical = |code: u32, pressed| {
            Some(InputEvent::Key {
                code: Keycode::new(code + 8),
                pressed,
                time_us: TIME_US,
                source: KeySource::Physical,
            })
        };
        assert_eq!(translated(key(30, true, 1)), physical(30, true));
        assert_eq!(translated(key(30, false, 0)), physical(30, false));
        assert_eq!(
            translated(key(30, true, 2)),
            None,
            "another keyboard holds it already"
        );
        assert_eq!(
            translated(key(30, false, 1)),
            None,
            "another keyboard still holds it"
        );
    }

    #[test]
    fn relative_motion_keeps_both_deltas() {
        let event = BackendEvent::PointerMotion {
            event: FakeMotion {
                delta: (3.5, -2.0),
                unaccel: (1.75, -1.0),
            },
        };
        assert_eq!(
            translated(event),
            Some(InputEvent::PointerMotion {
                delta: Point::new(3.5, -2.0),
                unaccel: Point::new(1.75, -1.0),
                time_us: TIME_US,
            })
        );
    }

    #[test]
    fn an_absolute_position_spans_the_absolute_space_and_is_dropped_without_one() {
        let event = || BackendEvent::PointerMotionAbsolute {
            event: FakeAbsolute {
                fraction: (0.5, 0.25),
            },
        };
        let at: Point<f64, OutputLogical> = Point::new(640.0, 180.0);
        assert_eq!(
            translated(event()),
            Some(InputEvent::PointerMotionAbsolute {
                output: OUTPUT,
                at,
                time_us: TIME_US,
            })
        );
        assert_eq!(
            Translator::<FakeDevice>::default().translate(event(), None),
            None
        );
    }

    /// M2 B4: on the TTY the space is the layout of every output, which can begin left of
    /// and above the output the positions are relative to.
    #[test]
    fn an_absolute_position_spans_an_area_beyond_its_output() {
        let event = BackendEvent::<Fake>::PointerMotionAbsolute {
            event: FakeAbsolute {
                fraction: (0.5, 0.25),
            },
        };
        let layout = AbsoluteSpace {
            output: OUTPUT,
            area: Rect::from_edges(-1920, -360, 3840, 1080).expect("a rectangle"),
        };

        let translated = Translator::<FakeDevice>::default().translate(event, Some(layout));

        assert_eq!(
            translated,
            Some(InputEvent::PointerMotionAbsolute {
                output: OUTPUT,
                at: Point::new(960.0, 0.0),
                time_us: TIME_US,
            })
        );
    }

    #[test]
    fn a_button_keeps_its_code() {
        for pressed in [true, false] {
            let event = BackendEvent::PointerButton {
                event: FakeButton {
                    code: 0x111,
                    pressed,
                    count: u32::from(pressed),
                },
            };
            assert_eq!(
                translated(event),
                Some(InputEvent::PointerButton {
                    button: 0x111,
                    pressed,
                    time_us: TIME_US,
                })
            );
        }
    }

    /// B4-04: two devices that hold the same button make one press and one release.
    #[test]
    fn a_button_is_translated_on_the_seats_first_press_and_last_release() {
        let button = |pressed, count| BackendEvent::PointerButton {
            event: FakeButton {
                code: 0x110,
                pressed,
                count,
            },
        };
        let translated_button = |pressed| {
            Some(InputEvent::PointerButton {
                button: 0x110,
                pressed,
                time_us: TIME_US,
            })
        };
        assert_eq!(translated(button(true, 1)), translated_button(true));
        assert_eq!(translated(button(false, 0)), translated_button(false));
        assert_eq!(
            translated(button(true, 2)),
            None,
            "another device holds it already"
        );
        assert_eq!(
            translated(button(false, 1)),
            None,
            "another device still holds it"
        );
    }

    #[test]
    fn a_tools_button_is_none_of_the_mices() {
        let mut translator = Translator::<FakeDevice>::default();
        let added = BackendEvent::DeviceAdded { device: tablet() };
        translator.translate::<Fake>(added, None);
        let mouse = |translator: &mut Translator<FakeDevice>, pressed, count| {
            let event = FakeButton {
                code: TOOLS_BUTTON,
                pressed,
                count,
            };
            translator
                .translate::<Fake>(BackendEvent::PointerButton { event }, None)
                .is_some()
        };
        let tool = |translator: &mut Translator<FakeDevice>, on| {
            let event = FakeTool {
                capabilities: TabletToolCapabilities::empty(),
                on,
            };
            translator
                .translate::<Fake>(BackendEvent::TabletToolButton { event }, None)
                .is_some()
        };

        // The seat counts the tool's in between.
        assert!(mouse(&mut translator, true, 1));
        assert!(tool(&mut translator, true));
        assert!(mouse(&mut translator, false, 1), "the mouse's went up");
        assert!(mouse(&mut translator, true, 2), "and down again");
        assert!(tool(&mut translator, false));
        assert!(!mouse(&mut translator, true, 2), "a second mouse's");
        assert!(!mouse(&mut translator, false, 1));
        assert!(mouse(&mut translator, false, 0));

        // A tablet that goes holds nothing.
        assert!(tool(&mut translator, true));
        let removed = BackendEvent::DeviceRemoved { device: tablet() };
        translator.translate::<Fake>(removed, None);
        assert!(mouse(&mut translator, true, 1));
    }

    #[test]
    fn a_wheels_scroll_has_its_value_and_clicks_on_the_axes_it_names() {
        assert_eq!(
            translated(axis(
                SmithayAxisSource::Wheel,
                [None, Some(15.0)],
                [None, Some(120.0)]
            )),
            frame(AxisSource::Wheel, [0.0, 15.0], [0, 120], [false, false])
        );
        assert_eq!(
            translated(axis(
                SmithayAxisSource::WheelTilt,
                [Some(-7.5), None],
                [Some(-60.0), None]
            )),
            frame(AxisSource::WheelTilt, [-7.5, 0.0], [-60, 0], [false, false]),
            "a high-resolution wheel's half click"
        );
    }

    #[test]
    fn a_fingers_scroll_of_zero_stops_its_axis() {
        assert_eq!(
            translated(axis(
                SmithayAxisSource::Finger,
                [Some(1.25), Some(-4.0)],
                [None, None]
            )),
            frame(AxisSource::Finger, [1.25, -4.0], [0, 0], [false, false])
        );
        assert_eq!(
            translated(axis(
                SmithayAxisSource::Finger,
                [None, Some(0.0)],
                [None, None]
            )),
            frame(AxisSource::Finger, [0.0, 0.0], [0, 0], [false, true])
        );
        assert_eq!(
            translated(axis(
                SmithayAxisSource::Continuous,
                [Some(0.0), Some(2.0)],
                [None, None]
            )),
            frame(AxisSource::Continuous, [0.0, 2.0], [0, 0], [true, false])
        );
        assert_eq!(
            translated(axis(
                SmithayAxisSource::Wheel,
                [None, Some(0.0)],
                [None, Some(0.0)]
            )),
            frame(AxisSource::Wheel, [0.0, 0.0], [0, 0], [false, false]),
            "a wheel never stops"
        );
    }

    #[test]
    fn the_gestures_keep_their_fingers_deltas_and_ends() {
        let cases: Vec<(BackendEvent<Fake>, GestureEvent)> = vec![
            (
                BackendEvent::GestureSwipeBegin {
                    event: FakeBegin { fingers: 3 },
                },
                GestureEvent::SwipeBegin {
                    fingers: 3,
                    time_us: TIME_US,
                },
            ),
            (
                BackendEvent::GestureSwipeUpdate {
                    event: FakeSwipe { delta: (4.0, -1.0) },
                },
                GestureEvent::SwipeUpdate {
                    delta: Point::new(4.0, -1.0),
                    time_us: TIME_US,
                },
            ),
            (
                BackendEvent::GestureSwipeEnd {
                    event: FakeEnd { cancelled: true },
                },
                GestureEvent::SwipeEnd {
                    cancelled: true,
                    time_us: TIME_US,
                },
            ),
            (
                BackendEvent::GesturePinchBegin {
                    event: FakeBegin { fingers: 2 },
                },
                GestureEvent::PinchBegin {
                    fingers: 2,
                    time_us: TIME_US,
                },
            ),
            (
                BackendEvent::GesturePinchUpdate {
                    event: FakePinch {
                        delta: (0.5, 0.25),
                        scale: 1.5,
                        rotation: -10.0,
                    },
                },
                GestureEvent::PinchUpdate {
                    delta: Point::new(0.5, 0.25),
                    scale: 1.5,
                    rotation: -10.0,
                    time_us: TIME_US,
                },
            ),
            (
                BackendEvent::GesturePinchEnd {
                    event: FakeEnd { cancelled: false },
                },
                GestureEvent::PinchEnd {
                    cancelled: false,
                    time_us: TIME_US,
                },
            ),
            (
                BackendEvent::GestureHoldBegin {
                    event: FakeBegin { fingers: 4 },
                },
                GestureEvent::HoldBegin {
                    fingers: 4,
                    time_us: TIME_US,
                },
            ),
            (
                BackendEvent::GestureHoldEnd {
                    event: FakeEnd { cancelled: true },
                },
                GestureEvent::HoldEnd {
                    cancelled: true,
                    time_us: TIME_US,
                },
            ),
        ];
        let mut translator = Translator::<FakeDevice>::default();
        translator.added(mouse());
        let id = translator.added(keyboard()).id;
        for (event, gesture) in cases {
            assert_eq!(
                translator.translate(event, Some(space())),
                Some(InputEvent::DeviceGesture(id, gesture))
            );
        }
    }

    #[test]
    fn touchpad_detection_accepts_tapping_without_gestures_only_on_pointers() {
        for (mut device, expected) in [(mouse(), true), (keyboard(), false)] {
            device.capabilities.push(FakeCapability::Tap);
            let mut translator = Translator::default();
            let info = translator.added(device);
            assert_eq!(info.touchpad, expected);
            let (_, defaults) = translator.device_mut(info.id).unwrap();
            assert_eq!(defaults.tap.is_some(), expected);
        }
    }

    #[test]
    fn a_switch_turned_names_its_device() {
        let toggled = |switch, state| BackendEvent::<Fake>::SwitchToggle {
            event: FakeToggle { switch, state },
        };
        let mut translator = Translator::default();
        translator.added(keyboard());
        let info = translator.added(lid());
        assert_eq!(info.switches().collect::<Vec<_>>(), [Switch::Lid]);
        for (switch, state, turned) in [
            (BackendSwitch::Lid, SwitchState::On, (Switch::Lid, true)),
            (BackendSwitch::Lid, SwitchState::Off, (Switch::Lid, false)),
            (
                BackendSwitch::TabletMode,
                SwitchState::On,
                (Switch::TabletMode, true),
            ),
        ] {
            assert_eq!(
                translator.translate(toggled(Some(switch), state), None),
                Some(InputEvent::Switch(SwitchTurned {
                    device: info.id,
                    switch: turned.0,
                    on: turned.1,
                }))
            );
        }
        let unknown = toggled(None, SwitchState::On);
        assert_eq!(translator.translate(unknown, None), None);
    }

    /// What every device of the fake backend says.
    fn device(id: u64, name: &str) -> DeviceInfo {
        DeviceInfo {
            usb_id: Some((0x056a, 0x0374)),
            integration: Integration::External,
            size_mm: Some([224.0, 148.0]),
            ..DeviceInfo::new(DeviceId(id), name)
        }
    }

    #[test]
    fn devices_get_new_ids_as_they_come_and_say_what_they_can_do() {
        let mut translator = Translator::default();
        let added = |translator: &mut Translator<FakeDevice>, device| {
            translator.translate::<Fake>(BackendEvent::DeviceAdded { device }, None)
        };

        assert_eq!(
            added(&mut translator, keyboard()),
            Some(InputEvent::DeviceAdded(DeviceInfo {
                keyboard: true,
                ..device(0, "a keyboard")
            }))
        );
        assert_eq!(
            added(&mut translator, mouse()),
            Some(InputEvent::DeviceAdded(DeviceInfo {
                pointer: true,
                ..device(1, "a mouse")
            }))
        );
        assert_eq!(
            added(&mut translator, touchpad()),
            Some(InputEvent::DeviceAdded(DeviceInfo {
                pointer: true,
                touchpad: true,
                ..device(2, "a touchpad")
            }))
        );
        assert_eq!(
            translator.device_mut(DeviceId(1)).map(|(d, _)| d.name),
            Some("a mouse")
        );

        assert_eq!(
            translator.translate::<Fake>(BackendEvent::DeviceRemoved { device: mouse() }, None),
            Some(InputEvent::DeviceRemoved(DeviceId(1)))
        );
        assert!(translator.device_mut(DeviceId(1)).is_none());
        assert_eq!(
            translator.translate::<Fake>(BackendEvent::DeviceRemoved { device: mouse() }, None),
            None,
            "removed already"
        );
        let ids: Vec<DeviceId> = translator.devices_mut().map(|(info, _)| info.id).collect();
        assert_eq!(ids, [DeviceId(0), DeviceId(2)]);

        assert_eq!(
            added(&mut translator, mouse()),
            Some(InputEvent::DeviceAdded(DeviceInfo {
                pointer: true,
                ..device(3, "a mouse")
            })),
            "plugged in again: a new id"
        );
    }

    #[test]
    fn a_tablets_tool_says_where_it_is_and_the_axes_it_has() {
        let mut translator = Translator::default();
        let Some(InputEvent::DeviceAdded(info)) =
            translator.translate::<Fake>(BackendEvent::DeviceAdded { device: tablet() }, None)
        else {
            panic!("no tablet");
        };
        assert_eq!(
            info,
            DeviceInfo {
                tablet: Some(TabletInfo {
                    syspath: None,
                    display: false,
                }),
                ..device(0, "a tablet")
            },
            "the vendor first"
        );
        let all = TabletToolCapabilities::all();
        let bare = TabletToolCapabilities::empty();
        let axes = ToolAxes {
            pressure: Some(0.6),
            distance: Some(0.1),
            tilt: Some([12.0, -7.0]),
            rotation: Some(90.0),
            slider: Some(-0.5),
        };
        let event = |action, capabilities, axes, wheel| {
            Some(InputEvent::Tablet(Box::new(ToolEvent {
                tablet: info.id,
                tool: pen(capabilities),
                action,
                at: [0.25, 0.75],
                delta: [3.0, -4.0],
                axes,
                wheel,
                time_us: TIME_US,
            })))
        };
        let tool = |capabilities, on| FakeTool { capabilities, on };
        let mut translate = |event| translator.translate::<Fake>(event, None);
        for (on, action) in [
            (true, ToolAction::ProximityIn),
            (false, ToolAction::ProximityOut),
        ] {
            assert_eq!(
                translate(BackendEvent::TabletToolProximity {
                    event: tool(all, on)
                }),
                event(action, all, axes, (0.0, 0))
            );
        }
        for on in [true, false] {
            assert_eq!(
                translate(BackendEvent::TabletToolTip {
                    event: tool(all, on)
                }),
                event(
                    ToolAction::Tip(on),
                    all,
                    axes,
                    if on { (30.0, 2) } else { (0.0, 0) }
                )
            );
            assert_eq!(
                translate(BackendEvent::TabletToolButton {
                    event: tool(all, on)
                }),
                event(ToolAction::Button(0x14b, on), all, axes, (0.0, 0)),
                "the wheel's last turn is not its own"
            );
        }
        assert_eq!(
            translate(BackendEvent::TabletToolAxis {
                event: tool(all, true)
            }),
            event(ToolAction::Axis, all, axes, (30.0, 2))
        );
        assert_eq!(
            translate(BackendEvent::TabletToolAxis {
                event: tool(all, false)
            }),
            event(ToolAction::Axis, all, axes, (0.0, 0)),
            "the wheel did not turn"
        );
        assert_eq!(
            translate(BackendEvent::TabletToolAxis {
                event: tool(bare, false)
            }),
            event(ToolAction::Axis, bare, ToolAxes::default(), (0.0, 0)),
            "a tool without axes gives none"
        );
        translate(BackendEvent::DeviceRemoved { device: tablet() });
        assert_eq!(
            translate(BackendEvent::TabletToolAxis {
                event: tool(all, false)
            }),
            None,
            "the tablet went"
        );
    }

    #[test]
    fn what_kokewm_does_not_take_is_dropped() {
        assert_eq!(translated(BackendEvent::Special(())), None);
    }

    /// The events of one screen's frame are one event; two screens do not mix.
    #[test]
    fn what_the_fingers_do_up_to_a_frame_is_one_event() {
        let mut translator = Translator::default();
        for name in ["a panel", "a pen display"] {
            let added = BackendEvent::<Fake>::DeviceAdded {
                device: touch_screen(name),
            };
            let added = translator.translate(added, None);
            assert!(matches!(added, Some(InputEvent::DeviceAdded(info)) if info.touch));
        }
        let touch = |screen, slot, x, y| FakeTouch {
            screen,
            slot,
            fraction: (x, y),
        };
        let mut says = |event| translator.translate::<Fake>(event, None);
        let change = |slot, action| FingerChange { slot, action };

        let down = |event| BackendEvent::TouchDown { event };
        let motion = |event| BackendEvent::TouchMotion { event };
        let frame = |screen| BackendEvent::TouchFrame {
            event: touch(screen, 0, 0.0, 0.0),
        };
        assert_eq!(says(down(touch("a panel", 0, 0.25, 0.5))), None);
        assert_eq!(says(down(touch("a pen display", 0, 1.0, 0.0))), None);
        assert_eq!(says(down(touch("a panel", 1, 0.75, 0.5))), None);
        assert_eq!(
            says(frame("a panel")),
            Some(InputEvent::Touch(TouchFrame {
                screen: DeviceId(0),
                changes: vec![
                    change(0, FingerAction::Down([0.25, 0.5])),
                    change(1, FingerAction::Down([0.75, 0.5])),
                ],
                time_us: TIME_US,
            }))
        );
        assert_eq!(says(motion(touch("a panel", 1, 0.5, 0.25))), None);
        let event = touch("a panel", 0, 0.0, 0.0);
        assert_eq!(says(BackendEvent::TouchUp { event }), None);
        let event = touch("a panel", 1, 0.0, 0.0);
        assert_eq!(says(BackendEvent::TouchCancel { event }), None);
        assert_eq!(
            says(frame("a panel")),
            Some(InputEvent::Touch(TouchFrame {
                screen: DeviceId(0),
                changes: vec![
                    change(1, FingerAction::Motion([0.5, 0.25])),
                    change(0, FingerAction::Up),
                    change(1, FingerAction::Cancel),
                ],
                time_us: TIME_US,
            }))
        );
        assert_eq!(says(frame("a panel")), None, "nothing happened in it");
        assert!(matches!(
            says(frame("a pen display")),
            Some(InputEvent::Touch(TouchFrame { screen: DeviceId(1), changes, .. }))
                if changes.len() == 1
        ));
    }

    #[test]
    fn a_screen_that_goes_takes_its_open_frame_along() {
        let mut translator = Translator::default();
        let device = || touch_screen("a panel");
        let added = || BackendEvent::<Fake>::DeviceAdded { device: device() };
        translator.translate(added(), None);
        let event = || FakeTouch {
            screen: "a panel",
            slot: 0,
            fraction: (0.5, 0.5),
        };
        let down = BackendEvent::<Fake>::TouchDown { event: event() };
        assert_eq!(translator.translate(down, None), None);
        let gone = BackendEvent::<Fake>::DeviceRemoved { device: device() };
        let gone = translator.translate(gone, None);
        assert_eq!(gone, Some(InputEvent::DeviceRemoved(DeviceId(0))));
        translator.translate(added(), None);
        let frame = BackendEvent::<Fake>::TouchFrame { event: event() };
        assert_eq!(translator.translate(frame, None), None);
    }
}
