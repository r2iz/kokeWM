// SPDX-License-Identifier: GPL-3.0-or-later
//! Idleness as a [`TestClient`] watches and inhibits it: ext-idle-notify-v1's notifications
//! and the events they receive, and idle-inhibit's inhibitors on its surfaces.

use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notification_v1::{
    self, ExtIdleNotificationV1,
};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notifier_v1::ExtIdleNotifierV1;
use wayland_protocols::wp::idle_inhibit::zv1::client::zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1;
use wayland_protocols::wp::idle_inhibit::zv1::client::zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1;

use super::{ClientError, ClientSurface, Events, TestClient};

/// An idle notification created by a [`TestClient`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientIdleNotification(usize);

/// An idle inhibitor created by a [`TestClient`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientIdleInhibitor(usize);

/// An event of an idle notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdleEvent {
    /// `idled`.
    Idled,
    /// `resumed`.
    Resumed,
}

/// The idle objects of a client and what they received.
#[derive(Default)]
pub(super) struct IdleObjects {
    pub(super) notifier: Option<ExtIdleNotifierV1>,
    pub(super) inhibit_manager: Option<ZwpIdleInhibitManagerV1>,
    /// Each notification (`None` once destroyed) and its events.
    notifications: Vec<(Option<ExtIdleNotificationV1>, Vec<IdleEvent>)>,
    /// Each inhibitor, `None` once destroyed.
    inhibitors: Vec<Option<ZwpIdleInhibitorV1>>,
}

impl TestClient {
    /// Asks to be told when the seat has been idle for `timeout_ms`: with idle inhibitors
    /// counting (`get_idle_notification`), or input alone (`get_input_idle_notification`).
    pub fn idle_notification(
        &mut self,
        timeout_ms: u32,
        input_only: bool,
    ) -> Result<ClientIdleNotification, ClientError> {
        let qh = self.queue.handle();
        let notifier = self
            .events
            .idle
            .notifier
            .clone()
            .ok_or(ClientError::MissingGlobal("ext_idle_notifier_v1"))?;
        let seat = self
            .events
            .seat
            .clone()
            .ok_or(ClientError::MissingGlobal("wl_seat"))?;
        let key = self.events.idle.notifications.len();
        let notification = if input_only {
            notifier.get_input_idle_notification(timeout_ms, &seat, &qh, key)
        } else {
            notifier.get_idle_notification(timeout_ms, &seat, &qh, key)
        };
        self.events
            .idle
            .notifications
            .push((Some(notification), Vec::new()));
        Ok(ClientIdleNotification(key))
    }

    /// The events `notification` received, in order.
    pub fn idle_events(&self, notification: ClientIdleNotification) -> Vec<IdleEvent> {
        self.events
            .idle
            .notifications
            .get(notification.0)
            .map_or_else(Vec::new, |(_, events)| events.clone())
    }

    /// Destroys `notification`.
    pub fn destroy_idle_notification(&mut self, notification: ClientIdleNotification) {
        if let Some((Some(n), _)) = self.events.idle.notifications.get_mut(notification.0) {
            n.destroy();
            self.events.idle.notifications[notification.0].0 = None;
        }
    }

    /// Inhibits idleness while `surface` (a toplevel's, a lock surface or a layer surface)
    /// is visible.
    pub fn inhibit_idle(
        &mut self,
        surface: ClientSurface,
    ) -> Result<ClientIdleInhibitor, ClientError> {
        let qh = self.queue.handle();
        let manager = self
            .events
            .idle
            .inhibit_manager
            .clone()
            .ok_or(ClientError::MissingGlobal("zwp_idle_inhibit_manager_v1"))?;
        let surface = self.events.wl_surface(surface)?.clone();
        let inhibitor = manager.create_inhibitor(&surface, &qh, ());
        self.events.idle.inhibitors.push(Some(inhibitor));
        Ok(ClientIdleInhibitor(self.events.idle.inhibitors.len() - 1))
    }

    /// Destroys `inhibitor`.
    pub fn destroy_idle_inhibitor(&mut self, inhibitor: ClientIdleInhibitor) {
        if let Some(i) = self
            .events
            .idle
            .inhibitors
            .get_mut(inhibitor.0)
            .and_then(Option::take)
        {
            i.destroy();
        }
    }
}

impl Dispatch<ExtIdleNotificationV1, usize> for Events {
    fn event(
        events: &mut Self,
        _notification: &ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        key: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let event = match event {
            ext_idle_notification_v1::Event::Idled => IdleEvent::Idled,
            ext_idle_notification_v1::Event::Resumed => IdleEvent::Resumed,
            _ => return,
        };
        if let Some((_, received)) = events.idle.notifications.get_mut(*key) {
            received.push(event);
        }
    }
}

delegate_noop!(Events: ignore ExtIdleNotifierV1);
delegate_noop!(Events: ignore ZwpIdleInhibitManagerV1);
delegate_noop!(Events: ignore ZwpIdleInhibitorV1);
