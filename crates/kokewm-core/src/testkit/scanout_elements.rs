// SPDX-License-Identifier: GPL-3.0-or-later
//! Elements a scanout chain may show on planes of their own, for tests of the planes: a solid
//! of any `Kind` whose storage is a client `wl_buffer` (or none), as a client's surface is,
//! and the in-process Wayland client those buffers belong to.

use std::os::unix::net::UnixStream;
use std::sync::Arc;

use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement, UnderlyingStorage};
use smithay::backend::renderer::utils::{Buffer, CommitCounter, DamageSet, OpaqueRegions};
use smithay::backend::renderer::{Color32F, Renderer};
use smithay::reexports::wayland_server::backend::ClientData;
use smithay::reexports::wayland_server::protocol::wl_buffer::{self, WlBuffer};
use smithay::reexports::wayland_server::{Client, DataInit, Dispatch, Display, DisplayHandle};
use smithay::utils::user_data::UserDataMap;
use smithay::utils::{Buffer as BufferCoords, Physical, Point, Rectangle, Scale};

/// A client of an in-process display whose `wl_buffer`s back [`PlaneElement`]s. Nothing
/// reads the client's end: the buffers' releases go nowhere.
pub(crate) struct ClientBuffers {
    display: Display<BufferHost>,
    client: Client,
    _client_end: UnixStream,
}

impl ClientBuffers {
    /// A display with one client.
    ///
    /// # Panics
    /// If the display or the client's socket cannot be made.
    pub(crate) fn new() -> Self {
        let display: Display<BufferHost> = Display::new().expect("a Wayland display");
        let (server_end, client_end) = UnixStream::pair().expect("a socket pair");
        let client = display
            .handle()
            .insert_client(server_end, Arc::new(NoData))
            .expect("the client");
        Self {
            display,
            client,
            _client_end: client_end,
        }
    }

    /// A new `wl_buffer` of the client, as Smithay holds one it shows (implicit sync).
    ///
    /// # Panics
    /// If the display refuses the resource.
    pub(crate) fn buffer(&mut self) -> Buffer {
        let handle: DisplayHandle = self.display.handle();
        let buffer = self
            .client
            .create_resource::<WlBuffer, (), BufferHost>(&handle, 1, ())
            .expect("a wl_buffer");
        Buffer::with_implicit(buffer)
    }
}

/// The display's state: it answers no request.
pub(crate) struct BufferHost;

impl Dispatch<WlBuffer, ()> for BufferHost {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _buffer: &WlBuffer,
        _request: wl_buffer::Request,
        _data: &(),
        _handle: &DisplayHandle,
        _init: &mut DataInit<'_, Self>,
    ) {
    }
}

struct NoData;

impl ClientData for NoData {}

/// An opaque solid of a `Kind`, whose identity survives across frames, with a client buffer
/// as its storage or none: a client's surface offered to a plane (`Kind::ScanoutCandidate`
/// with a buffer), a cursor (`Kind::Cursor`), or an element that only the renderer shows.
#[derive(Clone, Debug)]
pub(crate) struct PlaneElement {
    pub(crate) id: Id,
    pub(crate) geometry: Rectangle<i32, Physical>,
    pub(crate) commit: CommitCounter,
    pub(crate) color: Color32F,
    pub(crate) kind: Kind,
    pub(crate) buffer: Option<Buffer>,
}

impl PlaneElement {
    /// A solid of `kind` at `geometry`, without a buffer.
    pub(crate) fn new(kind: Kind, geometry: Rectangle<i32, Physical>, color: Color32F) -> Self {
        Self {
            id: Id::new(),
            geometry,
            commit: CommitCounter::default(),
            color,
            kind,
            buffer: None,
        }
    }

    /// A client's surface offered to a plane: a `Kind::ScanoutCandidate` showing `buffer`.
    pub(crate) fn client(geometry: Rectangle<i32, Physical>, buffer: Buffer) -> Self {
        Self {
            buffer: Some(buffer),
            ..Self::new(
                Kind::ScanoutCandidate,
                geometry,
                Color32F::new(0.0, 1.0, 0.0, 1.0),
            )
        }
    }

    /// The client commits `buffer`: the element shows it, as a new commit.
    pub(crate) fn commit(&mut self, buffer: Buffer) {
        self.buffer = Some(buffer);
        self.commit.increment();
    }

    /// The element moves by `(dx, dy)`.
    pub(crate) fn move_by(&mut self, dx: i32, dy: i32) {
        self.geometry.loc += Point::from((dx, dy));
    }

    fn solid(&self) -> SolidColorRenderElement {
        SolidColorRenderElement::new(
            self.id.clone(),
            self.geometry,
            self.commit,
            self.color,
            self.kind,
        )
    }
}

impl Element for PlaneElement {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, BufferCoords> {
        self.solid().src()
    }

    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.solid().geometry(scale)
    }

    fn damage_since(
        &self,
        scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        self.solid().damage_since(scale, commit)
    }

    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        self.solid().opaque_regions(scale)
    }

    fn kind(&self) -> Kind {
        self.kind
    }
}

impl<R: Renderer> RenderElement<R> for PlaneElement {
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        src: Rectangle<f64, BufferCoords>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        RenderElement::<R>::draw(
            &self.solid(),
            frame,
            src,
            dst,
            damage,
            opaque_regions,
            cache,
        )
    }

    fn underlying_storage(&self, _renderer: &mut R) -> Option<UnderlyingStorage<'_>> {
        self.buffer.as_ref().map(UnderlyingStorage::Wayland)
    }
}

/// The raster of `text` in the bundled test fonts, white, at scale 1.
///
/// # Panics
/// If it cannot be rasterized.
pub(crate) fn text_raster(text: &str) -> Arc<koke_text::TextRaster> {
    use koke_text::{
        FontFamily, FontLibrary, Overflow, RasterPaint, RasterSpec, TextStyle, Typesetter,
        TypesetterLimits,
    };
    let fonts = concat!(env!("CARGO_MANIFEST_DIR"), "/../koke-text/tests/fonts");
    let fonts = FontLibrary::from_dirs([fonts.into()], "ja_JP.UTF-8");
    let mut typesetter = Typesetter::load(&fonts, TypesetterLimits::default());
    let style = TextStyle::new(FontFamily::SansSerif, 14.0, 400, Overflow::Ellipsis);
    let shape = typesetter.shape(text, &style, f32::INFINITY);
    let spec = RasterSpec {
        scale: koke_geom::Scale120::ONE,
        paint: RasterPaint::Color([255; 4]),
        subpixel_x: 0,
    };
    Arc::new(typesetter.raster(shape.id, spec).expect("a raster"))
}
