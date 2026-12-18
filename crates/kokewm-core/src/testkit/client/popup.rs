// SPDX-License-Identifier: GPL-3.0-or-later
//! Popups as a [`TestClient`] makes them: xdg_popup surfaces of its toplevels, of its other
//! popups or of its layer surfaces, placed by an xdg_positioner, with or without a grab, and
//! what the compositor tells them (their configures, `repositioned` and `popup_done`).

use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::xdg::shell::client::xdg_popup::{self, XdgPopup};
use wayland_protocols::xdg::shell::client::xdg_positioner::{
    Anchor, ConstraintAdjustment, Gravity, XdgPositioner,
};
use wayland_protocols::xdg::shell::client::xdg_surface::{self, XdgSurface};

use super::{
    ClientError, ClientToplevel, Events, PreferredScales, ShmBuffer, ShmContents, TestClient,
};

/// A popup created by a [`TestClient`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientPopup(usize);

/// What a popup is the child of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopupParent {
    /// A toplevel of the client.
    Toplevel(ClientToplevel),
    /// Another popup of the client.
    Popup(ClientPopup),
    /// A layer surface of the client (the popup is created without a parent, then given to
    /// the layer surface: `zwlr_layer_surface_v1.get_popup`).
    Layer(super::ClientLayerSurface),
}

/// The rules of an xdg_positioner, in the parent's window geometry coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PopupSpec {
    /// The popup's size.
    pub size: (i32, i32),
    /// The anchor rectangle, `[x, y, w, h]`.
    pub anchor_rect: [i32; 4],
    /// The edge or corner of the anchor rectangle the popup is anchored to.
    pub anchor: Anchor,
    /// Where the popup goes from the anchor point.
    pub gravity: Gravity,
    /// How the compositor may move or resize a constrained popup.
    pub adjust: ConstraintAdjustment,
    /// Added to the position.
    pub offset: (i32, i32),
    /// The compositor places the popup again when its parent moves (xdg_positioner v3).
    pub reactive: bool,
}

impl PopupSpec {
    /// A popup of `size` whose top-left corner is at `at` (anchored to the top-left corner
    /// of a 1x1 rectangle there, towards the bottom right), not to be adjusted.
    pub fn at(at: (i32, i32), size: (i32, i32)) -> Self {
        Self {
            size,
            anchor_rect: [at.0, at.1, 1, 1],
            anchor: Anchor::TopLeft,
            gravity: Gravity::BottomRight,
            adjust: ConstraintAdjustment::empty(),
            offset: (0, 0),
            reactive: false,
        }
    }
}

/// An `xdg_popup.configure`, as completed by its `xdg_surface.configure`: where the popup
/// goes in its parent's window geometry coordinates, and its size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PopupConfigure {
    /// The position.
    pub at: (i32, i32),
    /// The size.
    pub size: (i32, i32),
}

/// A surface of a [`TestClient`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientSurface {
    /// A toplevel's surface.
    Toplevel(ClientToplevel),
    /// A popup's surface.
    Popup(ClientPopup),
    /// A lock surface.
    Lock(super::ClientLockSurface),
    /// A layer surface.
    Layer(super::ClientLayerSurface),
    /// A popup surface of the client's input method.
    InputPopup(super::ClientInputPopup),
    /// A subsurface.
    Subsurface(super::ClientSubsurface),
    /// The client's cursor surface (`TestClient::set_cursor_surface`).
    Cursor,
}

impl From<ClientToplevel> for ClientSurface {
    fn from(toplevel: ClientToplevel) -> Self {
        Self::Toplevel(toplevel)
    }
}

impl From<ClientPopup> for ClientSurface {
    fn from(popup: ClientPopup) -> Self {
        Self::Popup(popup)
    }
}

impl From<super::ClientLayerSurface> for ClientSurface {
    fn from(layer: super::ClientLayerSurface) -> Self {
        Self::Layer(layer)
    }
}

impl From<super::ClientInputPopup> for ClientSurface {
    fn from(popup: super::ClientInputPopup) -> Self {
        Self::InputPopup(popup)
    }
}

impl From<super::ClientSubsurface> for ClientSurface {
    fn from(subsurface: super::ClientSubsurface) -> Self {
        Self::Subsurface(subsurface)
    }
}

pub(super) struct Popup {
    surface: WlSurface,
    xdg_surface: XdgSurface,
    xdg_popup: XdgPopup,
    /// The popup configure waiting for its `xdg_surface.configure`.
    pending: Option<PopupConfigure>,
    last_configure: Option<PopupConfigure>,
    /// The serial of the latest configure not acknowledged yet.
    configure: Option<u32>,
    /// The token of the latest `repositioned`.
    repositioned: Option<u32>,
    buffer: Option<ShmBuffer>,
}

/// The user data of a popup's xdg_surface and xdg_popup: its index.
pub(super) struct PopupKey(usize);

impl TestClient {
    /// Creates a popup of `parent` placed by `spec`, without committing it: a grab
    /// ([`Self::grab_popup`]) goes before its initial commit ([`Self::commit_popup`]). Its
    /// surface is the one the client kept of the popup it hid last ([`Self::hide_popup`]),
    /// if any, else a new one.
    pub fn create_popup(
        &mut self,
        parent: PopupParent,
        spec: PopupSpec,
    ) -> Result<ClientPopup, ClientError> {
        let qh = self.queue.handle();
        let compositor = self.events.compositor()?;
        let wm_base = self.events.wm_base()?;
        let (parent, layer) = match parent {
            PopupParent::Toplevel(toplevel) => {
                let t = self
                    .events
                    .toplevel(toplevel)
                    .ok_or(ClientError::UnknownToplevel)?;
                let parent = t
                    .role
                    .as_ref()
                    .ok_or(ClientError::UnknownToplevel)?
                    .xdg_surface
                    .clone();
                (Some(parent), None)
            }
            PopupParent::Popup(popup) => {
                (Some(self.events.popup(popup)?.xdg_surface.clone()), None)
            }
            PopupParent::Layer(layer) => {
                let role = self
                    .events
                    .layers
                    .role(layer)
                    .ok_or(ClientError::UnknownLayerSurface)?
                    .clone();
                (None, Some(role))
            }
        };
        let surface = match self.events.hidden_popup_surface.take() {
            Some(surface) => surface,
            None => compositor.create_surface(&qh, ()),
        };
        let key = self.events.popups.len();
        let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, PopupKey(key));
        let positioner = positioner(&wm_base, &qh, &spec);
        let xdg_popup = xdg_surface.get_popup(parent.as_ref(), &positioner, &qh, PopupKey(key));
        positioner.destroy();
        if let Some(layer) = layer {
            layer.get_popup(&xdg_popup);
        }
        self.events.popups.push(Some(Popup {
            surface,
            xdg_surface,
            xdg_popup,
            pending: None,
            last_configure: None,
            configure: None,
            repositioned: None,
            buffer: None,
        }));
        Ok(ClientPopup(key))
    }

    /// Makes an xdg_positioner and sends it `set_parent_size(width, height)` alone
    /// (xdg_wm_base v3), whatever the numbers, as a misbehaving client may; the positioner is
    /// never used nor destroyed.
    pub fn send_positioner_parent_size(
        &mut self,
        width: i32,
        height: i32,
    ) -> Result<(), ClientError> {
        let wm_base = self.events.wm_base()?;
        let positioner = wm_base.create_positioner(&self.queue.handle(), ());
        positioner.set_parent_size(width, height);
        Ok(())
    }

    /// Makes `n` popups (at least one) of new surfaces, each given an xdg_surface first, then
    /// the popup role in turn from the first, each the child of the next one's xdg_surface
    /// (which has no role yet). With `cycle` the last is the child of the first's (one alone,
    /// of its own), as no client may (`xdg_wm_base.invalid_popup_parent`): its `get_popup`
    /// closes the cycle. Without, the last is the child of a further xdg_surface that has no
    /// role. Nothing is committed.
    pub fn create_popup_chain(
        &mut self,
        n: usize,
        cycle: bool,
    ) -> Result<Vec<ClientPopup>, ClientError> {
        let qh = self.queue.handle();
        let compositor = self.events.compositor()?;
        let wm_base = self.events.wm_base()?;
        let first = self.events.popups.len();
        let made: Vec<(WlSurface, XdgSurface)> = (0..n)
            .map(|i| {
                let surface = compositor.create_surface(&qh, ());
                let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, PopupKey(first + i));
                (surface, xdg_surface)
            })
            .collect();
        let last_parent = if cycle {
            made[0].1.clone()
        } else {
            let surface = compositor.create_surface(&qh, ());
            wm_base.get_xdg_surface(&surface, &qh, PopupKey(first + n))
        };
        let spec = PopupSpec::at((0, 0), (10, 10));
        for (i, (surface, xdg_surface)) in made.iter().enumerate() {
            let positioner = positioner(&wm_base, &qh, &spec);
            let parent = made.get(i + 1).map_or(&last_parent, |(_, parent)| parent);
            let xdg_popup =
                xdg_surface.get_popup(Some(parent), &positioner, &qh, PopupKey(first + i));
            positioner.destroy();
            self.events.popups.push(Some(Popup {
                surface: surface.clone(),
                xdg_surface: xdg_surface.clone(),
                xdg_popup,
                pending: None,
                last_configure: None,
                configure: None,
                repositioned: None,
                buffer: None,
            }));
        }
        Ok((first..first + n).map(ClientPopup).collect())
    }

    /// Asks for an explicit grab of `popup`, with the serial of the latest key or button
    /// press the client received. It applies with the popup's initial commit.
    pub fn grab_popup(&mut self, popup: ClientPopup) -> Result<(), ClientError> {
        let seat = self
            .events
            .seat
            .clone()
            .ok_or(ClientError::MissingGlobal("wl_seat"))?;
        let serial = self
            .events
            .seat_devices
            .input_serial()
            .ok_or(ClientError::NoInputSerial)?;
        self.events.popup(popup)?.xdg_popup.grab(&seat, serial);
        Ok(())
    }

    /// Asks for an explicit grab of `popup` with `serial`, which the client need not have
    /// received (a made-up serial, or another client's). It applies with the popup's
    /// initial commit.
    pub fn grab_popup_with_serial(
        &mut self,
        popup: ClientPopup,
        serial: u32,
    ) -> Result<(), ClientError> {
        let seat = self
            .events
            .seat
            .clone()
            .ok_or(ClientError::MissingGlobal("wl_seat"))?;
        self.events.popup(popup)?.xdg_popup.grab(&seat, serial);
        Ok(())
    }

    /// Commits `popup`'s surface without changing it (its initial commit, say).
    pub fn commit_popup(&mut self, popup: ClientPopup) -> Result<(), ClientError> {
        self.events.popup(popup)?.surface.commit();
        Ok(())
    }

    /// Sets `popup`'s window geometry (`[x, y, w, h]` in its surface coordinates); it
    /// applies with the next commit.
    pub fn set_popup_window_geometry(
        &mut self,
        popup: ClientPopup,
        rect: [i32; 4],
    ) -> Result<(), ClientError> {
        let [x, y, w, h] = rect;
        self.events
            .popup(popup)?
            .xdg_surface
            .set_window_geometry(x, y, w, h);
        Ok(())
    }

    /// Acknowledges `popup`'s latest configure, then attaches a new shm buffer holding
    /// `contents` and commits.
    pub fn ack_popup_and_attach(
        &mut self,
        popup: ClientPopup,
        contents: ShmContents,
    ) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let shm = self.events.shm()?;
        let id = self.events.next_shm_id();
        let buffer = ShmBuffer::new(&shm, &qh, contents, id)?;
        let p = self.events.popup_mut(popup)?;
        let serial = p.configure.take().ok_or(ClientError::NotConfigured)?;
        p.xdg_surface.ack_configure(serial);
        super::commit_buffer(&p.surface, &buffer.buffer);
        if let Some(old) = p.buffer.replace(buffer) {
            old.destroy();
        }
        Ok(())
    }

    /// Asks for `popup` to be placed again by `spec` (xdg_popup v3); the compositor answers
    /// with `repositioned(token)` and a configure.
    pub fn reposition_popup(
        &mut self,
        popup: ClientPopup,
        spec: PopupSpec,
        token: u32,
    ) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let wm_base = self.events.wm_base()?;
        let positioner = positioner(&wm_base, &qh, &spec);
        self.events
            .popup(popup)?
            .xdg_popup
            .reposition(&positioner, token);
        positioner.destroy();
        Ok(())
    }

    /// The latest configure `popup` received (acknowledged or not).
    pub fn popup_configure(&self, popup: ClientPopup) -> Option<PopupConfigure> {
        self.events.popup(popup).ok()?.last_configure
    }

    /// True if `popup` has received a configure it has not acknowledged yet.
    pub fn is_popup_configured(&self, popup: ClientPopup) -> bool {
        self.events
            .popup(popup)
            .is_ok_and(|p| p.configure.is_some())
    }

    /// What `popup`'s surface had been told to draw at when its first configure came; `None`
    /// before that configure.
    pub fn popup_preferred_scales_at_first_configure(
        &self,
        popup: ClientPopup,
    ) -> Option<PreferredScales> {
        let surface = &self.events.popup(popup).ok()?.surface;
        self.events.scales.told_at_first_configure(surface)
    }

    /// What `popup`'s surface was told to draw at.
    pub fn popup_preferred_scales(&self, popup: ClientPopup) -> PreferredScales {
        self.events.popup(popup).map_or_else(
            |_| PreferredScales::default(),
            |p| self.events.scales.told(&p.surface),
        )
    }

    /// The token of the latest `repositioned` `popup` received.
    pub fn popup_repositioned(&self, popup: ClientPopup) -> Option<u32> {
        self.events.popup(popup).ok()?.repositioned
    }

    /// The popups the compositor dismissed (`popup_done`), in the order it did.
    pub fn popups_done(&self) -> &[ClientPopup] {
        &self.events.popups_done
    }

    /// The `wl_output.name` of each output `popup`'s surface is on (entered and not left),
    /// sorted.
    pub fn popup_output_names(&self, popup: ClientPopup) -> Vec<String> {
        self.events.popup(popup).map_or_else(
            |_| Vec::new(),
            |p| self.events.entered_output_names(&p.surface),
        )
    }

    /// Destroys `popup` together with its surface and buffer, as a client does when it
    /// closes a menu or after `popup_done`.
    pub fn destroy_popup(&mut self, popup: ClientPopup) -> Result<(), ClientError> {
        let p = self
            .events
            .popups
            .get_mut(popup.0)
            .and_then(Option::take)
            .ok_or(ClientError::UnknownPopup)?;
        self.events.entered.retain(|(s, _)| *s != p.surface);
        p.xdg_popup.destroy();
        p.xdg_surface.destroy();
        p.surface.destroy();
        if let Some(buffer) = p.buffer {
            buffer.destroy();
        }
        Ok(())
    }

    /// Unmaps `popup` with a null buffer, keeping its xdg_popup and xdg_surface. xdg-shell
    /// lets a client map it again from a new initial commit, but kokeWM's Smithay does not:
    /// the null commit resets the popup's role, its parent too, and a later commit of it is
    /// refused (`not_constructed`), which ends the client. A test maps a new popup instead.
    pub fn unmap_popup(&mut self, popup: ClientPopup) -> Result<(), ClientError> {
        let p = self.events.popup_mut(popup)?;
        p.surface.attach(None, 0, 0);
        p.surface.commit();
        p.configure = None;
        Ok(())
    }

    /// Hides `popup` as Qt does (each tooltip and menu): its xdg_popup and xdg_surface go,
    /// then its surface is committed without a buffer and kept for the client's next popup
    /// ([`Self::create_popup`]).
    pub fn hide_popup(&mut self, popup: ClientPopup) -> Result<(), ClientError> {
        let p = self
            .events
            .popups
            .get_mut(popup.0)
            .and_then(Option::take)
            .ok_or(ClientError::UnknownPopup)?;
        self.events.entered.retain(|(s, _)| *s != p.surface);
        p.xdg_popup.destroy();
        p.xdg_surface.destroy();
        p.surface.attach(None, 0, 0);
        p.surface.commit();
        if let Some(buffer) = p.buffer {
            buffer.destroy();
        }
        if let Some(old) = self.events.hidden_popup_surface.replace(p.surface) {
            old.destroy();
        }
        Ok(())
    }
}

impl Events {
    fn popup(&self, popup: ClientPopup) -> Result<&Popup, ClientError> {
        self.popups
            .get(popup.0)
            .and_then(Option::as_ref)
            .ok_or(ClientError::UnknownPopup)
    }

    fn popup_mut(&mut self, popup: ClientPopup) -> Result<&mut Popup, ClientError> {
        self.popups
            .get_mut(popup.0)
            .and_then(Option::as_mut)
            .ok_or(ClientError::UnknownPopup)
    }

    /// The wl_surface of `surface`.
    pub(super) fn wl_surface(&self, surface: ClientSurface) -> Result<&WlSurface, ClientError> {
        match surface {
            ClientSurface::Toplevel(toplevel) => self
                .toplevel(toplevel)
                .map(|t| &t.surface)
                .ok_or(ClientError::UnknownToplevel),
            ClientSurface::Popup(popup) => self.popup(popup).map(|p| &p.surface),
            ClientSurface::Lock(lock) => self
                .lock
                .wl_surface(lock)
                .ok_or(ClientError::UnknownLockSurface),
            ClientSurface::Layer(layer) => self
                .layers
                .wl_surface(layer)
                .ok_or(ClientError::UnknownLayerSurface),
            ClientSurface::InputPopup(popup) => self
                .input_methods
                .popup_surface(popup)
                .ok_or(ClientError::UnknownInputPopup),
            ClientSurface::Subsurface(subsurface) => self
                .subsurfaces
                .get(subsurface.0)
                .map(|s| &s.surface)
                .ok_or(ClientError::UnknownSubsurface),
            ClientSurface::Cursor => self.cursor.wl_surface().ok_or(ClientError::UnknownBuffer),
        }
    }

    /// The client surface that received an event, including a subsurface.
    pub(super) fn surface_of(&self, surface: &WlSurface) -> Option<ClientSurface> {
        self.toplevel_of(surface)
            .map(ClientSurface::Toplevel)
            .or_else(|| {
                self.popups
                    .iter()
                    .position(|p| p.as_ref().is_some_and(|p| p.surface == *surface))
                    .map(|i| ClientSurface::Popup(ClientPopup(i)))
            })
            .or_else(|| self.lock.surface_of(surface).map(ClientSurface::Lock))
            .or_else(|| self.layers.surface_of(surface).map(ClientSurface::Layer))
            .or_else(|| {
                self.subsurfaces
                    .iter()
                    .position(|sub| sub.surface == *surface)
                    .map(|i| ClientSurface::Subsurface(super::ClientSubsurface(i)))
            })
            .or_else(|| {
                self.input_methods
                    .popup_of(surface)
                    .map(ClientSurface::InputPopup)
            })
    }
}

/// A positioner with the rules of `spec`.
fn positioner(
    wm_base: &wayland_protocols::xdg::shell::client::xdg_wm_base::XdgWmBase,
    qh: &QueueHandle<Events>,
    spec: &PopupSpec,
) -> XdgPositioner {
    let positioner = wm_base.create_positioner(qh, ());
    positioner.set_size(spec.size.0, spec.size.1);
    let [x, y, w, h] = spec.anchor_rect;
    positioner.set_anchor_rect(x, y, w, h);
    positioner.set_anchor(spec.anchor);
    positioner.set_gravity(spec.gravity);
    positioner.set_constraint_adjustment(spec.adjust);
    positioner.set_offset(spec.offset.0, spec.offset.1);
    if spec.reactive {
        positioner.set_reactive();
    }
    positioner
}

impl Dispatch<XdgSurface, PopupKey> for Events {
    fn event(
        events: &mut Self,
        _: &XdgSurface,
        event: xdg_surface::Event,
        key: &PopupKey,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event
            && let Ok(popup) = events.popup_mut(ClientPopup(key.0))
        {
            popup.configure = Some(serial);
            if let Some(pending) = popup.pending.take() {
                popup.last_configure = Some(pending);
            }
            let surface = popup.surface.clone();
            events.scales.configured(&surface);
        }
    }
}

impl Dispatch<XdgPopup, PopupKey> for Events {
    fn event(
        events: &mut Self,
        _: &XdgPopup,
        event: xdg_popup::Event,
        key: &PopupKey,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let popup = ClientPopup(key.0);
        if let xdg_popup::Event::PopupDone = event {
            events.popups_done.push(popup);
            return;
        }
        let Ok(p) = events.popup_mut(popup) else {
            return;
        };
        match event {
            xdg_popup::Event::Configure {
                x,
                y,
                width,
                height,
            } => {
                p.pending = Some(PopupConfigure {
                    at: (x, y),
                    size: (width, height),
                });
            }
            xdg_popup::Event::Repositioned { token } => p.repositioned = Some(token),
            _ => {}
        }
    }
}

wayland_client::delegate_noop!(Events: ignore XdgPositioner);
