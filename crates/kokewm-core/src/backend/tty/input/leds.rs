// SPDX-License-Identifier: GPL-3.0-or-later
//! The lock LEDs of the seat's keyboards (Caps Lock, Num Lock, Scroll Lock): libinput does
//! not light them itself. They show the app's keyboard state: each keyboard as it is added,
//! and every keyboard when the state changes.

use smithay::reexports::input as libinput;

use crate::input::DeviceInfo;
use crate::input::device::Leds;

/// A device whose lock LEDs can be lit: libinput's, or a test's fake.
pub(crate) trait Lamps {
    /// Lights `leds` and puts the others out.
    fn light(&mut self, leds: Leds);
}

/// What the keyboards' LEDs show.
#[derive(Debug, Default)]
pub(crate) struct KeyboardLeds {
    shown: Leds,
}

impl KeyboardLeds {
    /// Device `info` was added: a keyboard shows the LEDs.
    pub(crate) fn added<D: Lamps>(&self, info: &DeviceInfo, device: &mut D) {
        if info.keyboard {
            device.light(self.shown);
        }
    }

    /// The LEDs are `leds` from now on: if they changed, every keyboard among `devices`
    /// shows them.
    pub(crate) fn show<'a, D: Lamps + 'a>(
        &mut self,
        leds: Leds,
        devices: impl IntoIterator<Item = (&'a DeviceInfo, &'a mut D)>,
    ) {
        if leds == self.shown {
            return;
        }
        self.shown = leds;
        for (_, device) in devices.into_iter().filter(|(info, _)| info.keyboard) {
            device.light(leds);
        }
    }
}

impl Lamps for libinput::Device {
    fn light(&mut self, leds: Leds) {
        self.led_update(led_bits(leds));
    }
}

/// `leds` as libinput's mask.
fn led_bits(leds: Leds) -> libinput::Led {
    [
        (leds.caps, libinput::Led::CAPSLOCK),
        (leds.num, libinput::Led::NUMLOCK),
        (leds.scroll, libinput::Led::SCROLLLOCK),
    ]
    .into_iter()
    .filter(|&(lit, _)| lit)
    .fold(libinput::Led::empty(), |bits, (_, led)| bits | led)
}

#[cfg(test)]
mod tests {
    use smithay::reexports::input as libinput;

    use super::{KeyboardLeds, Lamps, led_bits};
    use crate::input::device::Leds;
    use crate::input::{DeviceId, DeviceInfo};

    /// A device that records what it is lit with.
    #[derive(Default)]
    struct FakeLamps(Vec<Leds>);

    impl Lamps for FakeLamps {
        fn light(&mut self, leds: Leds) {
            self.0.push(leds);
        }
    }

    fn device(id: u64, keyboard: bool) -> DeviceInfo {
        DeviceInfo {
            id: DeviceId(id),
            name: format!("device {id}"),
            keyboard,
            pointer: !keyboard,
            touchpad: false,
            tablet: None,
        }
    }

    const CAPS: Leds = Leds {
        caps: true,
        num: false,
        scroll: false,
    };

    /// Every keyboard shows a change, and only a change; a mouse shows nothing.
    #[test]
    fn the_keyboards_show_each_change_of_the_leds() {
        let mut leds = KeyboardLeds::default();
        let (keyboard, mouse) = (device(1, true), device(2, false));
        let mut lamps = [FakeLamps::default(), FakeLamps::default()];

        let [k, m] = &mut lamps;
        leds.show(CAPS, [(&keyboard, k), (&mouse, m)]);
        let [k, m] = &mut lamps;
        leds.show(CAPS, [(&keyboard, k), (&mouse, m)]);
        let [k, m] = &mut lamps;
        leds.show(Leds::default(), [(&keyboard, k), (&mouse, m)]);

        assert_eq!(lamps[0].0, [CAPS, Leds::default()]);
        assert!(lamps[1].0.is_empty());
    }

    /// A keyboard added (at the start, plugged in, or again after a VT switch) shows what
    /// the others show; a mouse shows nothing.
    #[test]
    fn a_keyboard_added_shows_the_leds() {
        let mut leds = KeyboardLeds::default();
        leds.show(CAPS, std::iter::empty::<(&DeviceInfo, &mut FakeLamps)>());

        let mut keyboard = FakeLamps::default();
        leds.added(&device(3, true), &mut keyboard);
        let mut mouse = FakeLamps::default();
        leds.added(&device(4, false), &mut mouse);

        assert_eq!(keyboard.0, [CAPS]);
        assert!(mouse.0.is_empty());
    }

    #[test]
    fn the_leds_are_libinputs_mask() {
        assert_eq!(led_bits(Leds::default()), libinput::Led::empty());
        assert_eq!(led_bits(CAPS), libinput::Led::CAPSLOCK);
        assert_eq!(
            led_bits(Leds {
                caps: false,
                num: true,
                scroll: true,
            }),
            libinput::Led::NUMLOCK | libinput::Led::SCROLLLOCK
        );
    }
}
