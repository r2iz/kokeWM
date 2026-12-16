// SPDX-License-Identifier: GPL-3.0-or-later
//! A [`TestClient`]'s asks for the compositor's keyboard shortcuts on one of its toplevels
//! (zwp_keyboard_shortcuts_inhibit_manager_v1), and what the compositor tells each.

use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::client::zwp_keyboard_shortcuts_inhibit_manager_v1::ZwpKeyboardShortcutsInhibitManagerV1;
use wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::client::zwp_keyboard_shortcuts_inhibitor_v1::{
    self, ZwpKeyboardShortcutsInhibitorV1,
};

use super::{ClientError, ClientToplevel, Events, TestClient};

/// A shortcuts inhibitor a [`TestClient`] made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientShortcutsInhibitor(usize);

/// The client's shortcuts inhibitors and what the compositor told them.
#[derive(Default)]
pub(super) struct ClientInhibitors {
    pub(super) manager: Option<ZwpKeyboardShortcutsInhibitManagerV1>,
    /// By [`ClientShortcutsInhibitor`]; `None` once destroyed.
    inhibitors: Vec<Option<ZwpKeyboardShortcutsInhibitorV1>>,
    /// Whether each was told `active` (true) or `inactive` (false), in order.
    told: Vec<Vec<bool>>,
}

impl TestClient {
    /// Asks the compositor to leave its shortcuts to `toplevel` while it has the keyboard.
    pub fn inhibit_shortcuts(
        &mut self,
        toplevel: ClientToplevel,
    ) -> Result<ClientShortcutsInhibitor, ClientError> {
        let qh = self.queue.handle();
        let surface = self
            .events
            .toplevel(toplevel)
            .ok_or(ClientError::UnknownToplevel)?
            .surface
            .clone();
        let seat = self
            .events
            .seat
            .clone()
            .ok_or(ClientError::MissingGlobal("wl_seat"))?;
        let inhibitors = &mut self.events.inhibitors;
        let manager = inhibitors
            .manager
            .as_ref()
            .ok_or(ClientError::MissingGlobal(
                "zwp_keyboard_shortcuts_inhibit_manager_v1",
            ))?;
        let id = inhibitors.inhibitors.len();
        inhibitors
            .inhibitors
            .push(Some(manager.inhibit_shortcuts(&surface, &seat, &qh, id)));
        inhibitors.told.push(Vec::new());
        Ok(ClientShortcutsInhibitor(id))
    }

    /// Destroys `inhibitor`.
    pub fn destroy_shortcuts_inhibitor(&mut self, inhibitor: ClientShortcutsInhibitor) {
        if let Some(proxy) = self
            .events
            .inhibitors
            .inhibitors
            .get_mut(inhibitor.0)
            .and_then(Option::take)
        {
            proxy.destroy();
        }
    }

    /// What the compositor told `inhibitor` so far, in order: `true` for `active`, `false`
    /// for `inactive`.
    pub fn shortcuts_inhibitor_events(&self, inhibitor: ClientShortcutsInhibitor) -> &[bool] {
        self.events
            .inhibitors
            .told
            .get(inhibitor.0)
            .map_or(&[], Vec::as_slice)
    }
}

impl Dispatch<ZwpKeyboardShortcutsInhibitorV1, usize> for Events {
    fn event(
        events: &mut Self,
        _: &ZwpKeyboardShortcutsInhibitorV1,
        event: zwp_keyboard_shortcuts_inhibitor_v1::Event,
        &id: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let active = match event {
            zwp_keyboard_shortcuts_inhibitor_v1::Event::Active => true,
            zwp_keyboard_shortcuts_inhibitor_v1::Event::Inactive => false,
            _ => return,
        };
        if let Some(told) = events.inhibitors.told.get_mut(id) {
            told.push(active);
        }
    }
}

delegate_noop!(Events: ignore ZwpKeyboardShortcutsInhibitManagerV1);
