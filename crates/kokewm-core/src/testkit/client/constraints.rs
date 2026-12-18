// SPDX-License-Identifier: GPL-3.0-or-later
//! What a game asks of the pointer, as a [`TestClient`] does it: a lock or a confinement of
//! the pointer on one of its toplevels (zwp_pointer_constraints_v1), with what the
//! compositor tells each, and the relative motions of its pointer (zwp_relative_pointer_v1).

use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::wp::pointer_constraints::zv1::client::zwp_confined_pointer_v1::{
    self, ZwpConfinedPointerV1,
};
use wayland_protocols::wp::pointer_constraints::zv1::client::zwp_locked_pointer_v1::{
    self, ZwpLockedPointerV1,
};
use wayland_protocols::wp::pointer_constraints::zv1::client::zwp_pointer_constraints_v1::{
    Lifetime, ZwpPointerConstraintsV1,
};
use wayland_protocols::wp::relative_pointer::zv1::client::zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1;
use wayland_protocols::wp::relative_pointer::zv1::client::zwp_relative_pointer_v1::{
    self, ZwpRelativePointerV1,
};

use super::{ClientError, ClientToplevel, Events, TestClient};

#[cfg(test)]
use wayland_protocols::wp::pointer_warp::v1::client::wp_pointer_warp_v1::WpPointerWarpV1;
#[cfg(test)]
delegate_noop!(Events: ignore WpPointerWarpV1);

#[cfg(test)]
impl TestClient {
    pub(crate) fn warp_pointer(
        &self,
        surface: impl Into<super::ClientSurface>,
        x: f64,
        y: f64,
        serial: u32,
    ) {
        self.events
            .constraints
            .warp
            .as_ref()
            .expect("wp_pointer_warp_v1")
            .warp_pointer(
                self.events.wl_surface(surface.into()).unwrap(),
                self.events.seat_devices.pointer().unwrap(),
                x,
                y,
                serial,
            );
    }
}

/// A pointer constraint a [`TestClient`] asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientConstraint(usize);

/// How long a constraint lasts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConstraintLifetime {
    /// It is gone once it stops holding.
    Oneshot,
    /// It holds again whenever the pointer comes back.
    Persistent,
}

/// What the compositor told a constraint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConstraintEvent {
    /// The lock holds.
    Locked,
    /// The lock stopped holding.
    Unlocked,
    /// The confinement holds.
    Confined,
    /// The confinement stopped holding.
    Unconfined,
}

/// A relative motion of the pointer, as the client received it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RelativeMotion {
    /// The accelerated motion, across.
    pub dx: f64,
    /// The accelerated motion, down.
    pub dy: f64,
    /// The motion as the device made it, across.
    pub dx_unaccel: f64,
    /// The motion as the device made it, down.
    pub dy_unaccel: f64,
}

/// The client's constraints and relative pointer, and what they received.
#[derive(Default)]
pub(super) struct ClientConstraints {
    #[cfg(test)]
    pub(super) warp: Option<WpPointerWarpV1>,
    pub(super) manager: Option<ZwpPointerConstraintsV1>,
    pub(super) relative_manager: Option<ZwpRelativePointerManagerV1>,
    relative: Option<ZwpRelativePointerV1>,
    /// By [`ClientConstraint`]; `None` once destroyed.
    constraints: Vec<Option<Constraint>>,
    /// What each constraint was told, by [`ClientConstraint`] (kept after its destruction).
    events: Vec<Vec<ConstraintEvent>>,
    relative_motions: Vec<RelativeMotion>,
}

enum Constraint {
    Locked(ZwpLockedPointerV1),
    Confined(ZwpConfinedPointerV1),
}

/// A lock or a confinement.
#[derive(Clone, Copy)]
enum Kind {
    Lock,
    Confine,
}

impl TestClient {
    /// Asks for the pointer to be locked on `toplevel`'s surface, where `region` (`[x, y,
    /// w, h]` in surface coordinates; all of the surface without) has it.
    pub fn lock_pointer(
        &mut self,
        toplevel: ClientToplevel,
        region: Option<[i32; 4]>,
        lifetime: ConstraintLifetime,
    ) -> Result<ClientConstraint, ClientError> {
        self.constrain(Kind::Lock, toplevel, region, lifetime)
    }

    /// Asks for the pointer to be confined to `toplevel`'s surface, where `region` (`[x, y,
    /// w, h]` in surface coordinates; all of the surface without) has it.
    pub fn confine_pointer(
        &mut self,
        toplevel: ClientToplevel,
        region: Option<[i32; 4]>,
        lifetime: ConstraintLifetime,
    ) -> Result<ClientConstraint, ClientError> {
        self.constrain(Kind::Confine, toplevel, region, lifetime)
    }

    /// Destroys `constraint`.
    pub fn destroy_constraint(&mut self, constraint: ClientConstraint) {
        match self
            .events
            .constraints
            .constraints
            .get_mut(constraint.0)
            .and_then(Option::take)
        {
            Some(Constraint::Locked(locked)) => locked.destroy(),
            Some(Constraint::Confined(confined)) => confined.destroy(),
            None => {}
        }
    }

    /// What the compositor told `constraint` so far, in order.
    pub fn constraint_events(&self, constraint: ClientConstraint) -> &[ConstraintEvent] {
        self.events
            .constraints
            .events
            .get(constraint.0)
            .map_or(&[], Vec::as_slice)
    }

    /// Gets the relative pointer of the seat's pointer, whose motions
    /// [`Self::relative_motions`] records.
    pub fn create_relative_pointer(&mut self) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let pointer = self
            .events
            .seat_devices
            .pointer()
            .cloned()
            .ok_or(ClientError::MissingGlobal("a wl_pointer"))?;
        let constraints = &mut self.events.constraints;
        let manager = constraints
            .relative_manager
            .as_ref()
            .ok_or(ClientError::MissingGlobal(
                "zwp_relative_pointer_manager_v1",
            ))?;
        constraints.relative = Some(manager.get_relative_pointer(&pointer, &qh, ()));
        Ok(())
    }

    /// The relative motions received so far, in order.
    pub fn relative_motions(&self) -> &[RelativeMotion] {
        &self.events.constraints.relative_motions
    }

    fn constrain(
        &mut self,
        kind: Kind,
        toplevel: ClientToplevel,
        region: Option<[i32; 4]>,
        lifetime: ConstraintLifetime,
    ) -> Result<ClientConstraint, ClientError> {
        let qh = self.queue.handle();
        let surface = self
            .events
            .toplevel(toplevel)
            .ok_or(ClientError::UnknownToplevel)?
            .surface
            .clone();
        let pointer = self
            .events
            .seat_devices
            .pointer()
            .cloned()
            .ok_or(ClientError::MissingGlobal("a wl_pointer"))?;
        let region = match region {
            Some([x, y, w, h]) => {
                let region = self.events.compositor()?.create_region(&qh, ());
                region.add(x, y, w, h);
                Some(region)
            }
            None => None,
        };
        let manager = self
            .events
            .constraints
            .manager
            .clone()
            .ok_or(ClientError::MissingGlobal("zwp_pointer_constraints_v1"))?;
        let lifetime = match lifetime {
            ConstraintLifetime::Oneshot => Lifetime::Oneshot,
            ConstraintLifetime::Persistent => Lifetime::Persistent,
        };
        let constraints = &mut self.events.constraints;
        let id = constraints.constraints.len();
        let constraint = match kind {
            Kind::Lock => Constraint::Locked(manager.lock_pointer(
                &surface,
                &pointer,
                region.as_ref(),
                lifetime,
                &qh,
                id,
            )),
            Kind::Confine => Constraint::Confined(manager.confine_pointer(
                &surface,
                &pointer,
                region.as_ref(),
                lifetime,
                &qh,
                id,
            )),
        };
        constraints.constraints.push(Some(constraint));
        constraints.events.push(Vec::new());
        if let Some(region) = region {
            region.destroy();
        }
        Ok(ClientConstraint(id))
    }
}

impl ClientConstraints {
    fn told(&mut self, id: usize, event: ConstraintEvent) {
        if let Some(events) = self.events.get_mut(id) {
            events.push(event);
        }
    }
}

impl Dispatch<ZwpLockedPointerV1, usize> for Events {
    fn event(
        events: &mut Self,
        _: &ZwpLockedPointerV1,
        event: zwp_locked_pointer_v1::Event,
        &id: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let event = match event {
            zwp_locked_pointer_v1::Event::Locked => ConstraintEvent::Locked,
            zwp_locked_pointer_v1::Event::Unlocked => ConstraintEvent::Unlocked,
            _ => return,
        };
        events.constraints.told(id, event);
    }
}

impl Dispatch<ZwpConfinedPointerV1, usize> for Events {
    fn event(
        events: &mut Self,
        _: &ZwpConfinedPointerV1,
        event: zwp_confined_pointer_v1::Event,
        &id: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let event = match event {
            zwp_confined_pointer_v1::Event::Confined => ConstraintEvent::Confined,
            zwp_confined_pointer_v1::Event::Unconfined => ConstraintEvent::Unconfined,
            _ => return,
        };
        events.constraints.told(id, event);
    }
}

impl Dispatch<ZwpRelativePointerV1, ()> for Events {
    fn event(
        events: &mut Self,
        _: &ZwpRelativePointerV1,
        event: zwp_relative_pointer_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_relative_pointer_v1::Event::RelativeMotion {
            dx,
            dy,
            dx_unaccel,
            dy_unaccel,
            ..
        } = event
        {
            events.constraints.relative_motions.push(RelativeMotion {
                dx,
                dy,
                dx_unaccel,
                dy_unaccel,
            });
        }
    }
}

delegate_noop!(Events: ignore ZwpPointerConstraintsV1);
delegate_noop!(Events: ignore ZwpRelativePointerManagerV1);
