// SPDX-License-Identifier: GPL-3.0-or-later
//! The seat's input devices on the TTY (m2-plan 4.10): libinput on the seat's udev, its
//! devices opened through the seat session, its events handed over by Smithay's
//! `LibinputInputBackend` and translated (`translate`, pure), and its devices set as the app
//! asks (`configure`), its keyboards' lock LEDs lit as the app's keyboard state says
//! (`leds`); what a device's hardware is is asked of it in `hardware`. The app suspends
//! libinput while the session is paused and resumes it on the activation; libinput then adds
//! the devices again.
//!
//! Only `LibinputSeat` touches real devices, and only in a TTY session: the tests use the
//! pure parts with fakes.

pub(crate) mod configure;
mod hardware;
pub(crate) mod leds;
pub(crate) mod translate;

use smithay::backend::input::InputEvent as BackendEvent;
use smithay::backend::libinput::{LibinputInputBackend, LibinputSessionInterface};
use smithay::backend::session::Session as _;
use smithay::backend::session::libseat::LibSeatSession;
use smithay::reexports::input::event::pointer::PointerButtonEvent;
use smithay::reexports::input::event::switch::SwitchEvent;
use smithay::reexports::input::event::{DeviceEvent, EventTrait as _};
use smithay::reexports::input::{Device, Event, Libinput};

use super::error::TtyError;
use crate::input::device::{DeviceSettings, Leds};
use crate::input::{DeviceId, InputEvent};
use configure::{Outcome, configure};
use leds::KeyboardLeds;
use translate::{AbsoluteSpace, SeatButtonCount, Translator};

/// libinput on the seat, and its devices.
pub(crate) struct LibinputSeat {
    context: Libinput,
    translator: Translator<Device>,
    leds: KeyboardLeds,
}

impl LibinputSeat {
    /// Starts libinput on `session`'s seat, which opens its devices; returns it with the
    /// event source of its events (for the app's loop).
    pub(crate) fn open(session: &LibSeatSession) -> Result<(Self, LibinputInputBackend), TtyError> {
        let mut context = Libinput::new_with_udev(LibinputSessionInterface::from(session.clone()));
        let seat = session.seat();
        context
            .udev_assign_seat(&seat)
            .map_err(|()| TtyError::InputSeat { seat })?;
        let source = LibinputInputBackend::new(context.clone());
        let seat = Self {
            context,
            translator: Translator::default(),
            leds: KeyboardLeds::default(),
        };
        Ok((seat, source))
    }

    /// `event` as kokeWM's event (see `translate`). A keyboard added shows the lock LEDs.
    pub(crate) fn translate(
        &mut self,
        event: BackendEvent<LibinputInputBackend>,
        absolute: Option<AbsoluteSpace>,
    ) -> Option<InputEvent> {
        let event = self.translator.translate(event, absolute)?;
        if let InputEvent::DeviceAdded(info) = &event
            && let Some((device, _)) = self.translator.device_mut(info.id)
        {
            self.leds.added(info, device);
        }
        Some(event)
    }

    /// The keyboards show `leds` from now on (each one, if they changed).
    pub(crate) fn show_leds(&mut self, leds: Leds) {
        self.leds.show(leds, self.translator.devices_mut());
    }

    /// Sets device `id` as `settings` say; returns what was asked of it.
    pub(crate) fn configure(&mut self, id: DeviceId, settings: &DeviceSettings) -> Vec<Outcome> {
        self.translator
            .device_mut(id)
            .map(|(device, defaults)| configure(device, settings, defaults))
            .unwrap_or_default()
    }

    /// The devices that came and went as libinput was started, suspended or resumed, and the
    /// switches that are on (a closed lid): to be taken right after. libinput does not tell the loop of them, so that Smithay's source
    /// would hand them over with the next input only. What a suspended device lets go of is
    /// left out: the app released it all.
    pub(crate) fn take_device_changes(&mut self) -> Vec<BackendEvent<LibinputInputBackend>> {
        self.context
            .by_ref()
            .filter_map(|event| match event {
                Event::Device(DeviceEvent::Added(event)) => Some(BackendEvent::DeviceAdded {
                    device: event.device(),
                }),
                Event::Device(DeviceEvent::Removed(event)) => Some(BackendEvent::DeviceRemoved {
                    device: event.device(),
                }),
                Event::Switch(SwitchEvent::Toggle(event)) => {
                    Some(BackendEvent::SwitchToggle { event })
                }
                _ => None,
            })
            .collect()
    }

    /// Lets the devices go while the session is paused.
    pub(crate) fn suspend(&mut self) {
        self.context.suspend();
    }

    /// Takes the devices again once the session is active.
    pub(crate) fn resume(&mut self) -> Result<(), TtyError> {
        self.context.resume().map_err(|()| TtyError::InputResume)
    }
}

impl SeatButtonCount for PointerButtonEvent {
    fn seat_count(&self) -> u32 {
        self.seat_button_count()
    }
}
