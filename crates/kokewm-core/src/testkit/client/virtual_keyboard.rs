// SPDX-License-Identifier: GPL-3.0-or-later
//! virtual-keyboard-unstable-v1 as a [`TestClient`] uses it: one virtual keyboard
//! (`zwp_virtual_keyboard_v1`) at a time, its keymap, keys and modifiers. The client must
//! hold the virtual keyboard's privilege for the global to be there.

use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;

use rustix::fs::{MemfdFlags, memfd_create};
use wayland_client::delegate_noop;
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1,
    zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
};

use super::{ClientError, Events, TestClient};

/// `wl_keyboard.keymap_format.xkb_v1`.
const XKB_V1: u32 = 1;

/// The virtual keyboard objects of a client.
#[derive(Default)]
pub(super) struct VirtualKeyboards {
    pub(super) manager: Option<ZwpVirtualKeyboardManagerV1>,
    keyboard: Option<ZwpVirtualKeyboardV1>,
    /// The time of the latest key, in milliseconds.
    time: u32,
}

impl VirtualKeyboards {
    /// Destroys the virtual keyboard, if there is one.
    pub(super) fn destroy(&mut self) {
        if let Some(keyboard) = self.keyboard.take() {
            keyboard.destroy();
        }
    }
}

impl TestClient {
    /// Creates the client's virtual keyboard on the seat, in place of the one it destroyed.
    pub fn create_virtual_keyboard(&mut self) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let seat = self
            .events
            .seat
            .clone()
            .ok_or(ClientError::MissingGlobal("wl_seat"))?;
        let keyboards = &mut self.events.virtual_keyboards;
        let manager = keyboards
            .manager
            .as_ref()
            .ok_or(ClientError::MissingGlobal(
                "zwp_virtual_keyboard_manager_v1",
            ))?;
        keyboards.keyboard = Some(manager.create_virtual_keyboard(&seat, &qh, ()));
        Ok(())
    }

    /// Hands the virtual keyboard `keymap`, an xkb keymap's text (sent with a terminating
    /// NUL, as a keymap file has it).
    pub fn virtual_keyboard_keymap(&mut self, keymap: &str) -> Result<(), ClientError> {
        let keyboard = self.virtual_keyboard()?;
        let mut bytes = keymap.as_bytes().to_vec();
        bytes.push(0);
        let file = memfd_create("kokewm-testkit-vk-keymap", MemfdFlags::CLOEXEC)
            .map(File::from)
            .map_err(|e| ClientError::Keymap(e.into()))?;
        file.write_all_at(&bytes, 0).map_err(ClientError::Keymap)?;
        let size = u32::try_from(bytes.len()).expect("a keymap is smaller than 4 GiB");
        keyboard.keymap(XKB_V1, file.as_fd(), size);
        Ok(())
    }

    /// Presses or releases the key of evdev code `key` on the virtual keyboard.
    pub fn virtual_key(&mut self, key: u32, pressed: bool) -> Result<(), ClientError> {
        let keyboard = self.virtual_keyboard()?;
        let keyboards = &mut self.events.virtual_keyboards;
        keyboards.time += 1;
        keyboard.key(keyboards.time, key, u32::from(pressed));
        Ok(())
    }

    /// Tells the compositor the virtual keyboard's modifiers.
    pub fn virtual_modifiers(&mut self, depressed: u32, locked: u32) -> Result<(), ClientError> {
        self.virtual_keyboard()?.modifiers(depressed, 0, locked, 0);
        Ok(())
    }

    /// Destroys the virtual keyboard.
    pub fn destroy_virtual_keyboard(&mut self) {
        self.events.virtual_keyboards.destroy();
    }

    fn virtual_keyboard(&self) -> Result<ZwpVirtualKeyboardV1, ClientError> {
        self.events
            .virtual_keyboards
            .keyboard
            .clone()
            .ok_or(ClientError::NoVirtualKeyboard)
    }
}

delegate_noop!(Events: ignore ZwpVirtualKeyboardManagerV1);
delegate_noop!(Events: ignore ZwpVirtualKeyboardV1);

impl TestClient {
    /// Start an ordinary virtual keyboard with the default US layout.
    pub fn start_virtual_keyboard(&mut self) -> Result<(), ClientError> {
        use smithay::input::keyboard::xkb;
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let map = xkb::Keymap::new_from_names(
            &context,
            "",
            "",
            "us",
            "",
            None,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .expect("US layout");
        self.create_virtual_keyboard()?;
        self.virtual_keyboard_keymap(&map.get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1))
    }
}
