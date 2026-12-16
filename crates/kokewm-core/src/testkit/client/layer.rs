// SPDX-License-Identifier: GPL-3.0-or-later
//! Layer surfaces as a [`TestClient`] makes them (wlr-layer-shell): panels, wallpapers and
//! launchers on an output (or on the one the compositor picks), and what the compositor
//! tells them (their configures and `closed`).

use wayland_client::protocol::wl_callback::{self, WlCallback};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::{
    Layer, ZwlrLayerShellV1,
};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    self, Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1,
};

use super::{ClientError, Events, PreferredScales, ShmBuffer, ShmContents, TestClient};

/// A layer surface created by a [`TestClient`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientLayerSurface(pub(super) usize);

/// What a layer surface asks for as it is created (its initial commit carries it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerSpec {
    /// The layer it is on.
    pub layer: Layer,
    /// The `wl_output.name` of its output; `None` lets the compositor pick one.
    pub output: Option<String>,
    /// Its size (0 on an axis it is anchored to both edges of: as large as the area).
    pub size: (u32, u32),
    /// The edges it is anchored to.
    pub anchor: Anchor,
    /// Its exclusive zone (0 none, -1 the whole output whatever the others reserve).
    pub exclusive_zone: i32,
    /// Its margins: top, right, bottom, left.
    pub margin: (i32, i32, i32, i32),
    /// Whether and how it takes the keyboard.
    pub keyboard: KeyboardInteractivity,
}

impl LayerSpec {
    /// A panel on `layer` along the top edge of the compositor's pick of an output,
    /// `height` high, reserving its height, that takes no keys.
    pub fn top_panel(layer: Layer, height: u32) -> Self {
        Self {
            layer,
            output: None,
            size: (0, height),
            anchor: Anchor::Top | Anchor::Left | Anchor::Right,
            exclusive_zone: i32::try_from(height).unwrap_or(i32::MAX),
            margin: (0, 0, 0, 0),
            keyboard: KeyboardInteractivity::None,
        }
    }

    /// A taskbar: a panel on the top layer along the bottom edge of the compositor's pick of
    /// an output, `height` high, reserving its height, that takes no keys (waybar's shape).
    pub fn bottom_bar(height: u32) -> Self {
        Self {
            anchor: Anchor::Bottom | Anchor::Left | Anchor::Right,
            ..Self::top_panel(Layer::Top, height)
        }
    }

    /// A surface of `size` in the middle of the compositor's pick of an output on `layer`,
    /// reserving nothing, that takes the keyboard as `keyboard` says (a launcher, say).
    pub fn centered(layer: Layer, size: (u32, u32), keyboard: KeyboardInteractivity) -> Self {
        Self {
            layer,
            output: None,
            size,
            anchor: Anchor::empty(),
            exclusive_zone: 0,
            margin: (0, 0, 0, 0),
            keyboard,
        }
    }

    /// An on-screen display: a surface of `size` in the middle of the compositor's pick of
    /// an output on the overlay layer (in front of the windows, the fullscreen ones too),
    /// reserving nothing, that takes no keys.
    pub fn osd(size: (u32, u32)) -> Self {
        Self::centered(Layer::Overlay, size, KeyboardInteractivity::None)
    }

    /// The same on the output named `output`.
    pub fn on(mut self, output: &str) -> Self {
        self.output = Some(output.to_owned());
        self
    }
}

/// The layer shell of a client and its layer surfaces.
#[derive(Default)]
pub(super) struct LayerObjects {
    pub(super) shell: Option<ZwlrLayerShellV1>,
    surfaces: Vec<LayerSurface>,
}

struct LayerSurface {
    surface: WlSurface,
    role: ZwlrLayerSurfaceV1,
    /// The serial of the latest configure not acknowledged yet.
    configure: Option<u32>,
    /// The size of every configure received, in order.
    sizes: Vec<(u32, u32)>,
    closed: bool,
    buffer: Option<ShmBuffer>,
    /// The frame callbacks answered.
    frames_done: usize,
}

/// The user data of a layer surface's frame callback: the surface's key.
struct LayerFrame(usize);

impl LayerObjects {
    /// The layer surface whose wl_surface is `surface`.
    pub(super) fn surface_of(&self, surface: &WlSurface) -> Option<ClientLayerSurface> {
        self.surfaces
            .iter()
            .position(|s| s.surface == *surface)
            .map(ClientLayerSurface)
    }

    /// The wl_surface of layer surface `layer`.
    pub(super) fn wl_surface(&self, layer: ClientLayerSurface) -> Option<&WlSurface> {
        self.surfaces.get(layer.0).map(|s| &s.surface)
    }

    /// The role object of layer surface `layer`.
    pub(super) fn role(&self, layer: ClientLayerSurface) -> Option<&ZwlrLayerSurfaceV1> {
        self.surfaces.get(layer.0).map(|s| &s.role)
    }

    fn get(&self, layer: ClientLayerSurface) -> Result<&LayerSurface, ClientError> {
        self.surfaces
            .get(layer.0)
            .ok_or(ClientError::UnknownLayerSurface)
    }

    fn get_mut(&mut self, layer: ClientLayerSurface) -> Result<&mut LayerSurface, ClientError> {
        self.surfaces
            .get_mut(layer.0)
            .ok_or(ClientError::UnknownLayerSurface)
    }
}

impl TestClient {
    /// Creates a layer surface as `spec` says and commits it (its initial commit, which the
    /// compositor answers with a configure).
    pub fn create_layer_surface(
        &mut self,
        spec: &LayerSpec,
    ) -> Result<ClientLayerSurface, ClientError> {
        let qh = self.queue.handle();
        let compositor = self.events.compositor()?;
        let shell = self
            .events
            .layers
            .shell
            .clone()
            .ok_or(ClientError::MissingGlobal("zwlr_layer_shell_v1"))?;
        let output = match &spec.output {
            Some(name) => Some(
                self.events
                    .outputs
                    .iter()
                    .find(|b| b.name.as_deref() == Some(name.as_str()))
                    .ok_or(ClientError::UnknownOutput)?
                    .output
                    .clone(),
            ),
            None => None,
        };
        let key = self.events.layers.surfaces.len();
        let surface = compositor.create_surface(&qh, ());
        let role = shell.get_layer_surface(
            &surface,
            output.as_ref(),
            spec.layer,
            "kokewm-test".into(),
            &qh,
            key,
        );
        send_spec(&role, spec);
        surface.commit();
        self.events.layers.surfaces.push(LayerSurface {
            surface,
            role,
            configure: None,
            sizes: Vec::new(),
            closed: false,
            buffer: None,
            frames_done: 0,
        });
        Ok(ClientLayerSurface(key))
    }

    /// The size every configure of `layer` asked for, in order.
    pub fn layer_sizes(&self, layer: ClientLayerSurface) -> Vec<(u32, u32)> {
        self.events
            .layers
            .get(layer)
            .map_or_else(|_| Vec::new(), |s| s.sizes.clone())
    }

    /// True if `layer` has received a configure it has not acknowledged yet.
    pub fn is_layer_configured(&self, layer: ClientLayerSurface) -> bool {
        self.events
            .layers
            .get(layer)
            .is_ok_and(|s| s.configure.is_some())
    }

    /// Acknowledges the latest configure of `layer`, then commits a white buffer of the size
    /// it asked for: the surface maps.
    pub fn ack_layer_and_attach(&mut self, layer: ClientLayerSurface) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let shm = self.events.shm()?;
        let id = self.events.next_shm_id();
        let s = self.events.layers.get_mut(layer)?;
        let serial = s.configure.take().ok_or(ClientError::NotConfigured)?;
        let (width, height) = *s.sizes.last().ok_or(ClientError::NotConfigured)?;
        let size = |v: u32| i32::try_from(v.max(1)).unwrap_or(i32::MAX);
        let buffer = ShmBuffer::new(
            &shm,
            &qh,
            ShmContents::White {
                width: size(width),
                height: size(height),
            },
            id,
        )?;
        s.role.ack_configure(serial);
        super::commit_buffer(&s.surface, &buffer.buffer);
        if let Some(old) = s.buffer.replace(buffer) {
            old.destroy();
        }
        Ok(())
    }

    /// Attaches the created dmabuf `buffer` to `layer` and commits.
    pub fn attach_layer_buffer(
        &mut self,
        layer: ClientLayerSurface,
        buffer: super::ClientBuffer,
    ) -> Result<(), ClientError> {
        let wl_buffer = self.events.attached_dmabuf(buffer)?;
        let s = self.events.layers.get(layer)?;
        super::commit_buffer(&s.surface, &wl_buffer);
        Ok(())
    }

    /// Acknowledges the latest configure of `layer` and commits, keeping its buffer.
    pub fn ack_layer(&mut self, layer: ClientLayerSurface) -> Result<(), ClientError> {
        let s = self.events.layers.get_mut(layer)?;
        let serial = s.configure.take().ok_or(ClientError::NotConfigured)?;
        s.role.ack_configure(serial);
        s.surface.commit();
        Ok(())
    }

    /// Sets the exclusive zone of `layer`; it applies with the next commit.
    pub fn set_layer_exclusive_zone(
        &mut self,
        layer: ClientLayerSurface,
        zone: i32,
    ) -> Result<(), ClientError> {
        self.events.layers.get(layer)?.role.set_exclusive_zone(zone);
        Ok(())
    }

    /// Sets how `layer` takes the keyboard; it applies with the next commit.
    pub fn set_layer_keyboard(
        &mut self,
        layer: ClientLayerSurface,
        keyboard: KeyboardInteractivity,
    ) -> Result<(), ClientError> {
        self.events
            .layers
            .get(layer)?
            .role
            .set_keyboard_interactivity(keyboard);
        Ok(())
    }

    /// Commits `layer`'s surface without changing it otherwise.
    pub fn commit_layer(&mut self, layer: ClientLayerSurface) -> Result<(), ClientError> {
        self.events.layers.get(layer)?.surface.commit();
        Ok(())
    }

    /// Asks again for what `spec` says (its layer, size, anchors, exclusive zone, margins
    /// and keyboard; not its output) and commits: an unmapped surface's initial commit.
    pub fn commit_layer_spec(
        &mut self,
        layer: ClientLayerSurface,
        spec: &LayerSpec,
    ) -> Result<(), ClientError> {
        let s = self.events.layers.get(layer)?;
        s.role.set_layer(spec.layer);
        send_spec(&s.role, spec);
        s.surface.commit();
        Ok(())
    }

    /// Attaches no buffer to `layer` and commits: it unmaps, back to the state right after
    /// its creation (what it asked for is forgotten: see [`Self::commit_layer_spec`]).
    pub fn unmap_layer(&mut self, layer: ClientLayerSurface) -> Result<(), ClientError> {
        let s = self.events.layers.get_mut(layer)?;
        s.surface.attach(None, 0, 0);
        s.surface.commit();
        s.configure = None;
        Ok(())
    }

    /// Requests a frame callback on `layer` and commits (nothing else changes).
    pub fn request_layer_frame(&mut self, layer: ClientLayerSurface) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let s = self.events.layers.get(layer)?;
        s.surface.frame(&qh, LayerFrame(layer.0));
        s.surface.commit();
        Ok(())
    }

    /// Draws `layer` again whole (its buffer attached again, damaged all over), asks for a
    /// frame callback and commits: an animated surface's next frame.
    pub fn redraw_layer(&mut self, layer: ClientLayerSurface) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let s = self.events.layers.get(layer)?;
        let buffer = s.buffer.as_ref().ok_or(ClientError::UnknownBuffer)?;
        let (width, height) = *s.sizes.last().ok_or(ClientError::NotConfigured)?;
        let size = |v: u32| i32::try_from(v.max(1)).unwrap_or(i32::MAX);
        s.surface.attach(Some(&buffer.buffer), 0, 0);
        s.surface.damage_buffer(0, 0, size(width), size(height));
        s.surface.frame(&qh, LayerFrame(layer.0));
        s.surface.commit();
        Ok(())
    }

    /// How many frame callbacks of `layer` the compositor answered.
    pub fn layer_frames_done(&self, layer: ClientLayerSurface) -> usize {
        self.events.layers.get(layer).map_or(0, |s| s.frames_done)
    }

    /// Whether the compositor said `layer` will no longer be shown (`closed`).
    pub fn is_layer_closed(&self, layer: ClientLayerSurface) -> bool {
        self.events.layers.get(layer).is_ok_and(|s| s.closed)
    }

    /// The `wl_output.name` of each output `layer`'s surface is on (entered and not left),
    /// sorted.
    pub fn layer_output_names(&self, layer: ClientLayerSurface) -> Vec<String> {
        self.events.layers.get(layer).map_or_else(
            |_| Vec::new(),
            |s| self.events.entered_output_names(&s.surface),
        )
    }

    /// What `layer`'s surface was told to draw at.
    pub fn layer_preferred_scales(&self, layer: ClientLayerSurface) -> PreferredScales {
        self.events.layers.get(layer).map_or_else(
            |_| PreferredScales::default(),
            |s| self.events.scales.told(&s.surface),
        )
    }

    /// Gets the wp_fractional_scale_v1 of `layer`'s surface, whose preferred scale
    /// [`Self::layer_preferred_scales`] shows.
    pub fn create_layer_fractional_scale(
        &mut self,
        layer: ClientLayerSurface,
    ) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let surface = self.events.layers.get(layer)?.surface.clone();
        self.events.scales.create_fractional(&surface, &qh)
    }

    /// Destroys `layer` together with its surface and buffer.
    pub fn destroy_layer_surface(&mut self, layer: ClientLayerSurface) -> Result<(), ClientError> {
        let s = self.events.layers.get_mut(layer)?;
        s.role.destroy();
        s.surface.destroy();
        if let Some(buffer) = s.buffer.take() {
            buffer.destroy();
        }
        let surface = s.surface.clone();
        self.events
            .entered
            .retain(|(entered, _)| *entered != surface);
        Ok(())
    }
}

/// Sends what `spec` asks for (but its layer and output) to `role`.
fn send_spec(role: &ZwlrLayerSurfaceV1, spec: &LayerSpec) {
    role.set_size(spec.size.0, spec.size.1);
    role.set_anchor(spec.anchor);
    role.set_exclusive_zone(spec.exclusive_zone);
    let (top, right, bottom, left) = spec.margin;
    role.set_margin(top, right, bottom, left);
    role.set_keyboard_interactivity(spec.keyboard);
}

impl Dispatch<ZwlrLayerSurfaceV1, usize> for Events {
    fn event(
        events: &mut Self,
        _role: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        key: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(s) = events.layers.surfaces.get_mut(*key) else {
            return;
        };
        match event {
            zwlr_layer_surface_v1::Event::Configure {
                serial,
                width,
                height,
            } => {
                s.configure = Some(serial);
                s.sizes.push((width, height));
            }
            zwlr_layer_surface_v1::Event::Closed => s.closed = true,
            _ => {}
        }
    }
}

impl Dispatch<WlCallback, LayerFrame> for Events {
    fn event(
        events: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        frame: &LayerFrame,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event
            && let Some(s) = events.layers.surfaces.get_mut(frame.0)
        {
            s.frames_done += 1;
        }
    }
}

delegate_noop!(Events: ignore ZwlrLayerShellV1);
