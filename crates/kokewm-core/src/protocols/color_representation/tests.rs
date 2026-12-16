// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m5b-plan Q5, m5b-tables 2.5 and 2.6): a real Wayland client against a display that
//! serves only Smithay's compositor, wl_shm and this module. Each error value has a red test,
//! the values are double-buffered, and destroying the object unsets them at the next commit.
//!
//! The commit's check runs in a pre-commit hook here, as the compositor's will (m5b-plan
//! wave 4): its contents are the buffer the commit attaches, else the one the surface shows.
//! The display knows a buffer's pixel format from the test ([`Harness::buffer`]): wl_shm has
//! no 4:2:0 format Smithay can map, so every buffer is a 1×1 ARGB8888 one, said to be of the
//! format the test names.

use std::collections::HashMap;
use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};

use rustix::fs::{MemfdFlags, memfd_create};
use smithay::backend::allocator::Fourcc;
use smithay::reexports::wayland_server::backend::ClientData;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer as ServerBuffer;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface as ServerSurface;
use smithay::reexports::wayland_server::{Client, Display, Resource as _};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{
    self, BufferAssignment, CompositorClientState, CompositorHandler, CompositorState,
    SurfaceAttributes,
};
use smithay::wayland::shm::{ShmHandler, ShmState};
use wayland_client::backend::protocol::ProtocolError;
use wayland_client::protocol::{
    wl_buffer::WlBuffer, wl_compositor::WlCompositor, wl_shm, wl_shm::WlShm, wl_surface::WlSurface,
};
use wayland_client::{Connection, EventQueue, Proxy, QueueHandle, WEnum};
use wayland_protocols::wp::color_representation::v1::client::{
    wp_color_representation_manager_v1::{self as manager, WpColorRepresentationManagerV1},
    wp_color_representation_surface_v1::{
        self as surface, AlphaMode, ChromaLocation, Coefficients, Range,
        WpColorRepresentationSurfaceV1,
    },
};

use super::{ColorRepresentation, PixelFamily, create_global, verify_commit};

/// The display's side.
struct Server {
    compositor: CompositorState,
    shm: ShmState,
    /// The surfaces made, in order.
    surfaces: Vec<ServerSurface>,
    /// The pixel format of each buffer, by its protocol id, as the test said.
    formats: Arc<Mutex<HashMap<u32, Fourcc>>>,
}

#[derive(Default)]
struct ServerClient {
    compositor: CompositorClientState,
}

impl ClientData for ServerClient {}

/// What the surface shows once the commit applies: the buffer it attaches, else the one it
/// shows (nothing here takes it from Smithay's current state), and none after a null attach.
fn contents(surface: &ServerSurface) -> Option<ServerBuffer> {
    compositor::with_states(surface, |states| {
        let mut attributes = states.cached_state.get::<SurfaceAttributes>();
        let pending = match &attributes.pending().buffer {
            Some(BufferAssignment::NewBuffer(buffer)) => Some(Some(buffer.clone())),
            Some(BufferAssignment::Removed) => Some(None),
            None => None,
        };
        pending.unwrap_or_else(|| match &attributes.current().buffer {
            Some(BufferAssignment::NewBuffer(buffer)) => Some(buffer.clone()),
            _ => None,
        })
    })
}

impl CompositorHandler for Server {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        &client
            .get_data::<ServerClient>()
            .expect("the harness's client")
            .compositor
    }

    fn new_surface(&mut self, surface: &ServerSurface) {
        let formats = self.formats.clone();
        compositor::add_pre_commit_hook::<Self, _>(surface, move |_, _, surface| {
            let family = contents(surface).map(|buffer| {
                let format = formats.lock().unwrap()[&buffer.id().protocol_id()];
                PixelFamily::of(format)
            });
            let _ = verify_commit(surface, family);
        });
        self.surfaces.push(surface.clone());
    }

    fn commit(&mut self, _surface: &ServerSurface) {}
}

impl BufferHandler for Server {
    fn buffer_destroyed(&mut self, _buffer: &ServerBuffer) {}
}

impl ShmHandler for Server {
    fn shm_state(&self) -> &ShmState {
        &self.shm
    }
}

smithay::delegate_dispatch2!(Server);

/// An event the manager was told.
#[derive(Debug, PartialEq, Eq)]
enum Offer {
    AlphaMode(AlphaMode),
    CoefficientsAndRange(Coefficients, Range),
    Done,
}

/// The client's side.
#[derive(Default)]
struct Told {
    compositor: Option<WlCompositor>,
    shm: Option<WlShm>,
    manager: Option<WpColorRepresentationManagerV1>,
    offers: Vec<Offer>,
    synced: u32,
}

/// The display and one client of it.
struct Harness {
    display: Display<Server>,
    server: Server,
    connection: Connection,
    queue: EventQueue<Told>,
    told: Told,
}

impl Harness {
    /// A display with the global, and a client that bound it, told what it is told.
    fn new() -> Self {
        let display = Display::<Server>::new().expect("a display");
        let mut handle = display.handle();
        let server = Server {
            compositor: CompositorState::new::<Server>(&handle),
            shm: ShmState::new::<Server>(&handle, Vec::new()),
            surfaces: Vec::new(),
            formats: Arc::default(),
        };
        create_global::<Server>(&handle);
        let (server_end, client_end) = UnixStream::pair().expect("a socket pair");
        handle
            .insert_client(server_end, Arc::new(ServerClient::default()))
            .expect("a client");
        let connection = Connection::from_socket(client_end).expect("a connection");
        let queue = connection.new_event_queue();
        connection.display().get_registry(&queue.handle(), ());
        let mut harness = Self {
            display,
            server,
            connection,
            queue,
            told: Told::default(),
        };
        harness.roundtrip();
        harness.roundtrip();
        assert!(harness.told.manager.is_some(), "the manager is bound");
        harness
    }

    fn qh(&self) -> QueueHandle<Told> {
        self.queue.handle()
    }

    /// Pumps both sides until the display answered a sync, or ended the client.
    fn roundtrip(&mut self) {
        let synced = self.told.synced;
        self.connection.display().sync(&self.qh(), ());
        for _ in 0..100 {
            let _ = self.connection.flush();
            self.display
                .dispatch_clients(&mut self.server)
                .expect("the display dispatches");
            self.display.flush_clients().expect("the display flushes");
            if let Some(guard) = self.queue.prepare_read() {
                let _ = guard.read();
            }
            let _ = self.queue.dispatch_pending(&mut self.told);
            if self.told.synced > synced || self.connection.protocol_error().is_some() {
                return;
            }
        }
        panic!("the display did not answer");
    }

    fn manager(&self) -> &WpColorRepresentationManagerV1 {
        self.told.manager.as_ref().expect("the manager")
    }

    fn surface(&self) -> WlSurface {
        self.told
            .compositor
            .as_ref()
            .expect("wl_compositor")
            .create_surface(&self.qh(), ())
    }

    /// A surface and its object.
    fn represented(&self) -> (WlSurface, WpColorRepresentationSurfaceV1) {
        let surface = self.surface();
        let object = self.manager().get_surface(&surface, &self.qh(), ());
        (surface, object)
    }

    /// A buffer the display takes to be of `format`.
    fn buffer(&mut self, format: Fourcc) -> WlBuffer {
        let file = File::from(memfd_create("kokewm-cr-test", MemfdFlags::CLOEXEC).expect("memfd"));
        file.set_len(4).expect("the pool's size");
        let shm = self.told.shm.as_ref().expect("wl_shm");
        let pool = shm.create_pool(file.as_fd(), 4, &self.qh(), ());
        let buffer = pool.create_buffer(0, 1, 1, 4, wl_shm::Format::Argb8888, &self.qh(), ());
        pool.destroy();
        self.server
            .formats
            .lock()
            .unwrap()
            .insert(buffer.id().protocol_id(), format);
        buffer
    }

    /// Attaches a buffer of `format` to `surface` and commits.
    fn show(&mut self, surface: &WlSurface, format: Fourcc) {
        let buffer = self.buffer(format);
        surface.attach(Some(&buffer), 0, 0);
        surface.commit();
    }

    /// The current metadata of the `index`th surface made.
    fn current(&self, index: usize) -> ColorRepresentation {
        compositor::with_states(&self.server.surfaces[index], |states| {
            *states.cached_state.get::<ColorRepresentation>().current()
        })
    }

    /// The error that ended the client, if one did.
    fn error(&self) -> Option<ProtocolError> {
        self.connection.protocol_error()
    }

    /// Asserts the client was ended with `code` of `interface`.
    fn assert_error(&self, interface: &str, code: u32) {
        let error = self.error().expect("a protocol error");
        assert_eq!(
            (error.object_interface.as_str(), error.code),
            (interface, code),
            "{error:?}"
        );
    }

    fn assert_no_error(&self) {
        let error = self.error();
        assert!(error.is_none(), "{error:?}");
    }
}

const MANAGER: &str = "wp_color_representation_manager_v1";
const SURFACE: &str = "wp_color_representation_surface_v1";

/// A request a test sends to a surface's object.
type Setter = fn(&WpColorRepresentationSurfaceV1);

fn code(error: surface::Error) -> u32 {
    error.into()
}

/// Sends `set_coefficients_and_range` with raw values, those outside the enums among them.
fn set_raw_coefficients(object: &WpColorRepresentationSurfaceV1, coefficients: u32, range: u32) {
    object
        .send_request(surface::Request::SetCoefficientsAndRange {
            coefficients: WEnum::from(coefficients),
            range: WEnum::from(range),
        })
        .expect("a live object");
}

/// m5b-tables 2.5: every alpha mode, the seven pairs in order, then `done`.
#[test]
fn the_manager_is_told_every_alpha_mode_and_the_seven_pairs_then_done() {
    use Coefficients as C;
    use Range as R;
    let harness = Harness::new();
    assert_eq!(
        harness.told.offers,
        [
            Offer::AlphaMode(AlphaMode::PremultipliedElectrical),
            Offer::AlphaMode(AlphaMode::PremultipliedOptical),
            Offer::AlphaMode(AlphaMode::Straight),
            Offer::CoefficientsAndRange(C::Identity, R::Full),
            Offer::CoefficientsAndRange(C::Bt709, R::Full),
            Offer::CoefficientsAndRange(C::Bt709, R::Limited),
            Offer::CoefficientsAndRange(C::Bt601, R::Full),
            Offer::CoefficientsAndRange(C::Bt601, R::Limited),
            Offer::CoefficientsAndRange(C::Bt2020, R::Full),
            Offer::CoefficientsAndRange(C::Bt2020, R::Limited),
            Offer::Done,
        ]
    );
}

#[test]
fn a_second_object_for_a_surface_is_the_surface_exists_error() {
    let mut harness = Harness::new();
    let (surface, _object) = harness.represented();
    harness.roundtrip();
    harness.assert_no_error();
    harness.manager().get_surface(&surface, &harness.qh(), ());
    harness.roundtrip();
    harness.assert_error(MANAGER, manager::Error::SurfaceExists.into());
}

/// The error is for a live object only (CR:69-70): one destroyed leaves room for a new one,
/// and other surfaces have their own.
#[test]
fn a_surface_takes_a_new_object_once_its_old_one_is_destroyed() {
    let mut harness = Harness::new();
    let (surface, object) = harness.represented();
    let (_other, _other_object) = harness.represented();
    harness.roundtrip();
    object.destroy();
    let again = harness.manager().get_surface(&surface, &harness.qh(), ());
    again.set_alpha_mode(AlphaMode::Straight);
    surface.commit();
    harness.roundtrip();
    harness.assert_no_error();
    assert_eq!(harness.current(0).alpha_mode(), super::AlphaMode::Straight);
}

#[test]
fn an_alpha_mode_outside_the_enum_is_the_alpha_mode_error() {
    let mut harness = Harness::new();
    let (_surface, object) = harness.represented();
    object
        .send_request(surface::Request::SetAlphaMode {
            alpha_mode: WEnum::from(3),
        })
        .expect("a live object");
    harness.roundtrip();
    harness.assert_error(SURFACE, code(surface::Error::AlphaMode));
}

/// Every alpha mode is offered and taken.
#[test]
fn every_alpha_mode_is_taken() {
    let mut harness = Harness::new();
    let (surface, object) = harness.represented();
    for (mode, taken) in [
        (
            AlphaMode::PremultipliedOptical,
            super::AlphaMode::PremultipliedOptical,
        ),
        (AlphaMode::Straight, super::AlphaMode::Straight),
        (
            AlphaMode::PremultipliedElectrical,
            super::AlphaMode::PremultipliedElectrical,
        ),
    ] {
        object.set_alpha_mode(mode);
        surface.commit();
        harness.roundtrip();
        harness.assert_no_error();
        assert_eq!(harness.current(0).alpha_mode(), taken);
    }
}

/// m5b-tables 2.5: the identity in limited range, a matrix not offered, and values outside
/// either enum.
#[test]
fn a_pair_not_offered_is_the_coefficients_error() {
    let identity: u32 = Coefficients::Identity.into();
    let fcc: u32 = Coefficients::Fcc.into();
    let bt709: u32 = Coefficients::Bt709.into();
    let full: u32 = Range::Full.into();
    let limited: u32 = Range::Limited.into();
    for (coefficients, range) in [
        (identity, limited),
        (fcc, full),
        (Coefficients::Ictcp.into(), limited),
        (99, full),
        (bt709, 9),
        (0, full),
    ] {
        let mut harness = Harness::new();
        let (_surface, object) = harness.represented();
        set_raw_coefficients(&object, coefficients, range);
        harness.roundtrip();
        harness.assert_error(SURFACE, code(surface::Error::Coefficients));
    }
}

#[test]
fn a_chroma_location_outside_the_enum_is_the_chroma_location_error() {
    for value in [0, 7] {
        let mut harness = Harness::new();
        let (_surface, object) = harness.represented();
        object
            .send_request(surface::Request::SetChromaLocation {
                chroma_location: WEnum::from(value),
            })
            .expect("a live object");
        harness.roundtrip();
        harness.assert_error(SURFACE, code(surface::Error::ChromaLocation));
    }
}

/// The protocol has no way to advertise chroma locations: all six are taken (m5b-plan 3 の
/// 13), each H.273's.
#[test]
fn every_chroma_location_is_taken() {
    use koke_color::ycbcr::ChromaLocation as H273;
    let mut harness = Harness::new();
    let (surface, object) = harness.represented();
    for (location, h273) in [
        (ChromaLocation::Type0, H273::Type0),
        (ChromaLocation::Type1, H273::Type1),
        (ChromaLocation::Type2, H273::Type2),
        (ChromaLocation::Type3, H273::Type3),
        (ChromaLocation::Type4, H273::Type4),
        (ChromaLocation::Type5, H273::Type5),
    ] {
        object.set_chroma_location(location);
        surface.commit();
        harness.roundtrip();
        harness.assert_no_error();
        assert_eq!(harness.current(0).chroma_location(), h273);
    }
}

/// Each setter once the surface is destroyed (CR:120-121); destroying the object is still
/// allowed.
#[test]
fn a_setter_after_the_surface_is_gone_is_the_inert_error() {
    let setters: [Setter; 3] = [
        |object| object.set_alpha_mode(AlphaMode::Straight),
        |object| object.set_coefficients_and_range(Coefficients::Bt709, Range::Limited),
        |object| object.set_chroma_location(ChromaLocation::Type2),
    ];
    for set in setters {
        let mut harness = Harness::new();
        let (surface, object) = harness.represented();
        surface.destroy();
        harness.roundtrip();
        harness.assert_no_error();
        set(&object);
        harness.roundtrip();
        harness.assert_error(SURFACE, code(surface::Error::Inert));
    }
}

#[test]
fn an_inert_object_can_be_destroyed() {
    let mut harness = Harness::new();
    let (surface, object) = harness.represented();
    surface.destroy();
    object.destroy();
    harness.roundtrip();
    harness.assert_no_error();
}

/// m5b-tables 2.5: an RGB format with a YCbCr matrix, a YCbCr format with the identity, and
/// a chroma location on RGB, each in the commit that attaches the buffer.
#[test]
fn a_commit_whose_contents_do_not_fit_is_the_pixel_format_error() {
    let cases: [(Fourcc, Setter); 4] = [
        (Fourcc::Xrgb8888, |object| {
            object.set_coefficients_and_range(Coefficients::Bt709, Range::Limited);
        }),
        (Fourcc::Nv12, |object| {
            object.set_coefficients_and_range(Coefficients::Identity, Range::Full);
        }),
        (Fourcc::Xrgb8888, |object| {
            object.set_chroma_location(ChromaLocation::Type2);
        }),
        (Fourcc::Yuyv, |object| {
            object.set_chroma_location(ChromaLocation::Type0);
        }),
    ];
    for (format, set) in cases {
        let mut harness = Harness::new();
        let (surface, object) = harness.represented();
        set(&object);
        harness.roundtrip();
        harness.assert_no_error();
        harness.show(&surface, format);
        harness.roundtrip();
        harness.assert_error(SURFACE, code(surface::Error::PixelFormat));
    }
}

/// A commit that attaches nothing is checked against the buffer the surface shows.
#[test]
fn a_commit_of_metadata_alone_is_checked_against_the_shown_buffer() {
    let mut harness = Harness::new();
    let (surface, object) = harness.represented();
    harness.show(&surface, Fourcc::Xrgb8888);
    harness.roundtrip();
    harness.assert_no_error();
    object.set_coefficients_and_range(Coefficients::Bt601, Range::Full);
    surface.commit();
    harness.roundtrip();
    harness.assert_error(SURFACE, code(surface::Error::PixelFormat));
}

/// m5b-tables 2.5's contents: before any buffer, and in a commit that removes it, nothing is
/// checked; the values that fit YCbCr stay set for the next YCbCr buffer.
#[test]
fn a_commit_without_contents_is_not_checked() {
    let mut harness = Harness::new();
    let (surface, object) = harness.represented();
    object.set_coefficients_and_range(Coefficients::Bt709, Range::Limited);
    object.set_chroma_location(ChromaLocation::Type0);
    surface.commit();
    harness.roundtrip();
    harness.assert_no_error();

    harness.show(&surface, Fourcc::Nv12);
    harness.roundtrip();
    harness.assert_no_error();
    surface.attach(None, 0, 0);
    surface.commit();
    harness.roundtrip();
    harness.assert_no_error();
    harness.show(&surface, Fourcc::P010);
    harness.roundtrip();
    harness.assert_no_error();
}

/// The values the commit fits are those it applies: unset ones, and a fitting set, pass.
#[test]
fn fitting_contents_pass_the_commit() {
    let mut harness = Harness::new();
    let (surface, object) = harness.represented();
    harness.show(&surface, Fourcc::Xrgb8888);
    object.set_coefficients_and_range(Coefficients::Identity, Range::Full);
    object.set_alpha_mode(AlphaMode::Straight);
    surface.commit();
    harness.roundtrip();
    harness.assert_no_error();

    object.set_coefficients_and_range(Coefficients::Bt2020, Range::Limited);
    object.set_chroma_location(ChromaLocation::Type2);
    harness.show(&surface, Fourcc::P010);
    harness.roundtrip();
    harness.assert_no_error();
}

/// The setters apply at the commit, not before (CR:201, :262, :281).
#[test]
fn values_are_double_buffered() {
    use koke_color::ycbcr::{ChromaLocation as H273, YcbcrCoefficients, YcbcrModel, YcbcrRange};
    let mut harness = Harness::new();
    let (surface, object) = harness.represented();
    object.set_alpha_mode(AlphaMode::PremultipliedOptical);
    object.set_coefficients_and_range(Coefficients::Bt2020, Range::Full);
    object.set_chroma_location(ChromaLocation::Type3);
    harness.roundtrip();
    assert!(harness.current(0).is_unset(), "applied before the commit");

    surface.commit();
    harness.roundtrip();
    let current = harness.current(0);
    assert_eq!(current.alpha_mode(), super::AlphaMode::PremultipliedOptical);
    assert_eq!(
        current.ycbcr(),
        YcbcrModel::new(YcbcrCoefficients::Bt2020, YcbcrRange::Full)
    );
    assert_eq!(current.chroma_location(), H273::Type3);

    object.set_alpha_mode(AlphaMode::Straight);
    harness.roundtrip();
    assert_eq!(
        harness.current(0).alpha_mode(),
        super::AlphaMode::PremultipliedOptical,
        "kept until the next commit"
    );
    surface.commit();
    harness.roundtrip();
    let current = harness.current(0);
    assert_eq!(current.alpha_mode(), super::AlphaMode::Straight);
    assert_eq!(current.chroma_location(), H273::Type3, "the others stay");
    harness.assert_no_error();
}

/// CR:152-160: destroying the object unsets every value, at the next commit.
#[test]
fn destroying_the_object_unsets_the_values_at_the_next_commit() {
    let mut harness = Harness::new();
    let (surface, object) = harness.represented();
    object.set_alpha_mode(AlphaMode::Straight);
    object.set_coefficients_and_range(Coefficients::Bt709, Range::Limited);
    surface.commit();
    harness.roundtrip();
    assert!(!harness.current(0).is_unset());

    object.destroy();
    harness.roundtrip();
    assert!(!harness.current(0).is_unset(), "unset before the commit");
    surface.commit();
    harness.roundtrip();
    assert!(harness.current(0).is_unset());
    harness.assert_no_error();
}

/// Once unset, the old values no longer meet the commit's check: an RGB buffer after a YCbCr
/// matrix was destroyed passes.
#[test]
fn a_commit_after_the_destroy_checks_no_old_value() {
    let mut harness = Harness::new();
    let (surface, object) = harness.represented();
    object.set_coefficients_and_range(Coefficients::Bt709, Range::Limited);
    harness.show(&surface, Fourcc::Nv12);
    harness.roundtrip();
    harness.assert_no_error();
    object.destroy();
    harness.show(&surface, Fourcc::Xrgb8888);
    harness.roundtrip();
    harness.assert_no_error();
    assert!(harness.current(0).is_unset());
}

/// CR:62-65: destroying the manager leaves the surfaces' objects as they are.
#[test]
fn destroying_the_manager_leaves_the_objects_working() {
    let mut harness = Harness::new();
    let (surface, object) = harness.represented();
    harness.manager().destroy();
    object.set_alpha_mode(AlphaMode::Straight);
    surface.commit();
    harness.roundtrip();
    harness.assert_no_error();
    assert_eq!(harness.current(0).alpha_mode(), super::AlphaMode::Straight);
}

mod client {
    //! The client's dispatch: it binds the globals it needs and records the manager's offers.

    use wayland_client::protocol::{
        wl_buffer::{self, WlBuffer},
        wl_callback::{self, WlCallback},
        wl_compositor::{self, WlCompositor},
        wl_registry::{self, WlRegistry},
        wl_shm::{self, WlShm},
        wl_shm_pool::{self, WlShmPool},
        wl_surface::{self, WlSurface},
    };
    use wayland_client::{Connection, Dispatch, QueueHandle, WEnum};
    use wayland_protocols::wp::color_representation::v1::client::{
        wp_color_representation_manager_v1::{self as manager, WpColorRepresentationManagerV1},
        wp_color_representation_surface_v1::{self as surface, WpColorRepresentationSurfaceV1},
    };

    use super::{Offer, Told};

    impl Dispatch<WlRegistry, ()> for Told {
        fn event(
            told: &mut Self,
            registry: &WlRegistry,
            event: wl_registry::Event,
            (): &(),
            _: &Connection,
            qh: &QueueHandle<Self>,
        ) {
            if let wl_registry::Event::Global {
                name, interface, ..
            } = event
            {
                match interface.as_str() {
                    "wl_compositor" => told.compositor = Some(registry.bind(name, 1, qh, ())),
                    "wl_shm" => told.shm = Some(registry.bind(name, 1, qh, ())),
                    "wp_color_representation_manager_v1" => {
                        told.manager = Some(registry.bind(name, 1, qh, ()));
                    }
                    _ => {}
                }
            }
        }
    }

    impl Dispatch<WpColorRepresentationManagerV1, ()> for Told {
        fn event(
            told: &mut Self,
            _: &WpColorRepresentationManagerV1,
            event: manager::Event,
            (): &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            let known = |value: WEnum<_>| match value {
                WEnum::Value(value) => value,
                WEnum::Unknown(value) => panic!("an unknown value {value}"),
            };
            told.offers.push(match event {
                manager::Event::SupportedAlphaMode { alpha_mode } => {
                    Offer::AlphaMode(known(alpha_mode))
                }
                manager::Event::SupportedCoefficientsAndRanges {
                    coefficients,
                    range,
                } => {
                    let coefficients = match coefficients {
                        WEnum::Value(value) => value,
                        WEnum::Unknown(value) => panic!("unknown coefficients {value}"),
                    };
                    let range = match range {
                        WEnum::Value(value) => value,
                        WEnum::Unknown(value) => panic!("an unknown range {value}"),
                    };
                    Offer::CoefficientsAndRange(coefficients, range)
                }
                manager::Event::Done => Offer::Done,
                _ => unreachable!("the manager has no other event"),
            });
        }
    }

    impl Dispatch<WlCallback, ()> for Told {
        fn event(
            told: &mut Self,
            _: &WlCallback,
            event: wl_callback::Event,
            (): &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let wl_callback::Event::Done { .. } = event {
                told.synced += 1;
            }
        }
    }

    /// Objects whose events these tests ignore.
    macro_rules! ignored {
        ($($interface:ty => $event:ty),* $(,)?) => {$(
            impl Dispatch<$interface, ()> for Told {
                fn event(
                    _: &mut Self,
                    _: &$interface,
                    _: $event,
                    (): &(),
                    _: &Connection,
                    _: &QueueHandle<Self>,
                ) {
                }
            }
        )*};
    }

    ignored!(
        WlCompositor => wl_compositor::Event,
        WlSurface => wl_surface::Event,
        WlShm => wl_shm::Event,
        WlShmPool => wl_shm_pool::Event,
        WlBuffer => wl_buffer::Event,
        WpColorRepresentationSurfaceV1 => surface::Event,
    );
}
