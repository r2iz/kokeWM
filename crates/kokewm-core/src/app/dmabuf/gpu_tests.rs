// SPDX-License-Identifier: GPL-3.0-or-later
//! The client textures' imports on the render node (L3, feature `gpu-tests`; Note 5 of the M6
//! notes): bounded however many buffers a client keeps alive, and back to zero once the
//! buffers die, as a swapchain is made again and again or its client disconnects. Small
//! buffers (64x48) and the GPU fixture's renderer and import check.

use std::time::Duration;

use koke_gpu::census_keys::IMAGE_IMPORTED_DMABUF;
use koke_time::MonoTime;
use smithay::backend::allocator::{Fourcc as DrmFourcc, Modifier as DrmModifier};

use crate::app::census_keys::{DMABUF_BUFFERS, DMABUF_DESTROYED_ALIVE, FENCE_WAITS};
use crate::testkit::client::{
    ClientBuffer, ClientToplevel, DmabufCreate, DmabufSpec, DmabufSpecPlane, TestClient,
};
use crate::testkit::gpu_fixture::GpuFixture;
use crate::vk_smithay::cache::{DMABUF_CACHE, MAX_IMPORTS};
use crate::vk_smithay::testing;

/// The client's buffers (`testkit::client`).
const CLIENT: (i32, i32) = (64, 48);

/// A time of the tests' own maintenance, `secs` after an arbitrary start.
fn at(secs: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_secs(1000 + secs))
}

/// The renderer's cached client textures and the device's imported dmabufs.
fn imports(gpu: &mut GpuFixture) -> (u64, u64) {
    let census = gpu.env().census().snapshot();
    (
        census.count(DMABUF_CACHE),
        census.count(IMAGE_IMPORTED_DMABUF),
    )
}

/// The census lines of the clients' dmabufs: live buffers, destroyed ones still alive.
fn buffer_lines(gpu: &mut GpuFixture) -> (u64, u64) {
    let census = gpu.fixture().census();
    (
        census.count(DMABUF_BUFFERS),
        census.count(DMABUF_DESTROYED_ALIVE),
    )
}

/// The idle maintenance at `now`, as the runtime's: the renderer's imports, then the
/// dmabufs' census; then the GPU settles, so that what was let go is destroyed.
fn maintain(gpu: &mut GpuFixture, now: MonoTime) {
    gpu.renderer().borrow_mut().maintain_imports(now);
    gpu.fixture().state_mut().sweep_dmabuf_buffers(now);
    gpu.settle();
}

/// A GBM buffer of the client's size, made a wl_buffer of `client` (its import check runs at
/// the next pump); the buffer object stays the test's.
fn client_dmabuf(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
) -> (ClientBuffer, koke_gpu::testing::TestBuffer) {
    let (w, h) = (CLIENT.0 as u32, CLIENT.1 as u32);
    let modifier = DrmModifier::from(
        koke_gpu::testing::render_modifier(gpu.env().device(), koke_gpu::Fourcc::XRGB8888).0,
    );
    let bo = testing::render_buffer(gpu.env(), w, h, DrmFourcc::Xrgb8888, modifier);
    let planes = bo.planes();
    let spec = DmabufSpec {
        width: CLIENT.0,
        height: CLIENT.1,
        fourcc: DrmFourcc::Xrgb8888 as u32,
        modifier: bo.modifier().0,
        planes: planes
            .iter()
            .map(|p| DmabufSpecPlane {
                fd: p.fd.try_clone_to_owned().expect("dup a plane fd"),
                offset: p.offset,
                stride: p.stride,
            })
            .collect(),
    };
    drop(planes);
    let buffer = client
        .create_dmabuf_with(spec, DmabufCreate::Immediate)
        .expect("a client dmabuf");
    (buffer, bo)
}

/// Shows `buffer` on `toplevel` and presents a frame of it.
fn show(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
    toplevel: ClientToplevel,
    buffer: ClientBuffer,
) {
    client
        .attach_buffer(toplevel, buffer)
        .expect("a new buffer");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    gpu.fixture()
        .pump_until(&mut [client], |f, _| f.census().count(FENCE_WAITS) == 0)
        .expect("the commit applies");
    assert!(gpu.present(), "a frame is committed");
    gpu.release_host_buffers();
}

/// A client that keeps 600 buffers alive, only imported by their checks: the renderer keeps
/// at most its bound of them imported, and none once they went unused past the idle limit,
/// while the client's buffers stay alive; destroyed, they are counted no more.
#[test]
fn a_client_keeping_600_buffers_alive_stays_within_the_bound() {
    let mut gpu = GpuFixture::new("a_client_keeping_600_buffers_alive_stays_within_the_bound");
    let mut client = gpu.fixture().connect().expect("a client");
    let made: Vec<_> = (0..600)
        .map(|_| client_dmabuf(&mut gpu, &mut client))
        .collect();
    gpu.fixture().roundtrip(&mut client).expect("the checks");
    let checked = (imports(&mut gpu), buffer_lines(&mut gpu));

    maintain(&mut gpu, at(0));
    let bounded = imports(&mut gpu);
    maintain(&mut gpu, at(11));
    let idle = (imports(&mut gpu), buffer_lines(&mut gpu));

    assert_eq!(checked, ((600, 600), (600, 0)), "every buffer is checked");
    assert_eq!(bounded, (MAX_IMPORTS as u64, MAX_IMPORTS as u64));
    assert_eq!(idle, ((0, 0), (600, 0)), "the client keeps its buffers");

    for (buffer, _) in &made {
        client.destroy_dmabuf(*buffer).expect("destroyed");
    }
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    maintain(&mut gpu, at(14));
    assert_eq!(buffer_lines(&mut gpu), (0, 0));
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    drop(made);
    gpu.finish();
}

/// A video client makes its swapchain again and again (a resize, a new stream), destroying
/// the old one's buffers: once they die, nothing of them stays imported or counted, and
/// nothing destroyed stays alive.
#[test]
fn repeated_swapchain_recreation_returns_to_zero_after_the_buffers_die() {
    let mut gpu =
        GpuFixture::new("repeated_swapchain_recreation_returns_to_zero_after_the_buffers_die");
    let mut client = gpu.fixture().connect().expect("a client");
    let toplevel = client.create_toplevel().expect("a toplevel");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let mut old: Vec<(ClientBuffer, koke_gpu::testing::TestBuffer)> = Vec::new();
    for round in 0..20 {
        let swapchain: Vec<_> = (0..4)
            .map(|_| client_dmabuf(&mut gpu, &mut client))
            .collect();
        gpu.fixture().roundtrip(&mut client).expect("the checks");
        for (index, (buffer, _)) in swapchain.iter().enumerate() {
            if round == 0 && index == 0 {
                client
                    .ack_configure_and_attach_buffer(toplevel, *buffer)
                    .expect("the first commit");
                gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
                assert!(gpu.present(), "a frame is committed");
                gpu.release_host_buffers();
            } else {
                show(&mut gpu, &mut client, toplevel, *buffer);
            }
        }
        for (buffer, _) in old.drain(..) {
            client.destroy_dmabuf(buffer).expect("destroyed");
        }
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        gpu.settle();
        old = swapchain;
    }
    let shown = (imports(&mut gpu), buffer_lines(&mut gpu));

    client.destroy_toplevel(toplevel).expect("destroyed");
    for (buffer, _) in &old {
        client.destroy_dmabuf(*buffer).expect("destroyed");
    }
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    if gpu.present() {
        gpu.release_host_buffers();
    }
    gpu.settle();
    maintain(&mut gpu, at(3));

    assert_eq!(shown, ((4, 4), (4, 0)), "only the last swapchain");
    assert_eq!(
        (imports(&mut gpu), buffer_lines(&mut gpu)),
        ((0, 0), (0, 0))
    );
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    drop(old);
    gpu.finish();
}

/// A client that disconnects with a buffer shown and others only checked leaves nothing
/// imported or counted.
#[test]
fn a_disconnect_returns_the_imports_to_zero() {
    let mut gpu = GpuFixture::new("a_disconnect_returns_the_imports_to_zero");
    let mut client = gpu.fixture().connect().expect("a client");
    let toplevel = client.create_toplevel().expect("a toplevel");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let made: Vec<_> = (0..50)
        .map(|_| client_dmabuf(&mut gpu, &mut client))
        .collect();
    gpu.fixture().roundtrip(&mut client).expect("the checks");
    client
        .ack_configure_and_attach_buffer(toplevel, made[0].0)
        .expect("the first commit");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(gpu.present(), "a frame is committed");
    gpu.release_host_buffers();
    let connected = (imports(&mut gpu), buffer_lines(&mut gpu));

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    if gpu.present() {
        gpu.release_host_buffers();
    }
    gpu.settle();
    maintain(&mut gpu, at(3));

    assert_eq!(connected, ((50, 50), (50, 0)));
    assert_eq!(
        (imports(&mut gpu), buffer_lines(&mut gpu)),
        ((0, 0), (0, 0))
    );
    drop(made);
    gpu.finish();
}

/// Past the bound, imports only checked at creation go before one a frame used, however
/// recently they were made: the shown buffer's import stays the one its surface holds, and
/// is not counted twice.
#[test]
fn past_the_bound_checked_imports_go_before_a_shown_one() {
    let mut gpu = GpuFixture::new("past_the_bound_checked_imports_go_before_a_shown_one");
    let mut client = gpu.fixture().connect().expect("a client");
    let toplevel = client.create_toplevel().expect("a toplevel");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let shown = client_dmabuf(&mut gpu, &mut client);
    gpu.fixture().roundtrip(&mut client).expect("the check");
    client
        .ack_configure_and_attach_buffer(toplevel, shown.0)
        .expect("the first commit");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(gpu.present(), "a frame is committed");
    gpu.release_host_buffers();
    let checked: Vec<_> = (0..MAX_IMPORTS)
        .map(|_| client_dmabuf(&mut gpu, &mut client))
        .collect();
    gpu.fixture().roundtrip(&mut client).expect("the checks");

    maintain(&mut gpu, at(0));

    assert_eq!(
        imports(&mut gpu),
        (MAX_IMPORTS as u64, MAX_IMPORTS as u64),
        "the shown buffer's import is among those kept"
    );
    client.destroy_toplevel(toplevel).expect("destroyed");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    drop((shown, checked));
    gpu.finish();
}

/// Where the tests that look at a window's pixels put it: its corner on the output.
const AT: (i32, i32) = (16, 16);

/// A buffer of the client's size whose left half is red and right half blue, made a
/// wl_buffer of `client` (as [`client_dmabuf`]).
fn painted_dmabuf(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
) -> (ClientBuffer, koke_gpu::testing::TestBuffer) {
    let (w, h) = (CLIENT.0 as u32, CLIENT.1 as u32);
    let bo = testing::painted_buffer(gpu.env(), (w, h), |x, _| {
        if x < w / 2 { [255, 0, 0] } else { [0, 0, 255] }
    });
    let planes = bo.planes();
    let spec = DmabufSpec {
        width: CLIENT.0,
        height: CLIENT.1,
        fourcc: DrmFourcc::Xrgb8888 as u32,
        modifier: bo.modifier().0,
        planes: planes
            .iter()
            .map(|p| DmabufSpecPlane {
                fd: p.fd.try_clone_to_owned().expect("dup a plane fd"),
                offset: p.offset,
                stride: p.stride,
            })
            .collect(),
    };
    drop(planes);
    let buffer = client
        .create_dmabuf_with(spec, DmabufCreate::Immediate)
        .expect("a client dmabuf");
    (buffer, bo)
}

/// Whether `image` shows the painted buffer at [`AT`]: red in the middle of its left half,
/// blue in the middle of its right half, each well inside the window.
fn shows_painted(image: &koke_render::reference::Image8) -> bool {
    let (x, y) = (AT.0 as u32, AT.1 as u32);
    let (w, h) = (CLIENT.0 as u32, CLIENT.1 as u32);
    let near = |a: [u8; 4], b: [u8; 3]| a[..3].iter().zip(b).all(|(&a, b)| a.abs_diff(b) <= 2);
    near(image.rgba(x + w / 4, y + h / 2), [255, 0, 0])
        && near(image.rgba(x + 3 * w / 4, y + h / 2), [0, 0, 255])
}

/// A mapped toplevel of `client` showing a painted buffer at [`AT`], one frame presented.
fn showing_painted(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
) -> (
    ClientToplevel,
    (ClientBuffer, koke_gpu::testing::TestBuffer),
) {
    use crate::app::policy::bridge::Effect;
    use crate::wm::ops::WmOp;
    let toplevel = client.create_toplevel().expect("a toplevel");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    let made = painted_dmabuf(gpu, client);
    gpu.fixture().roundtrip(client).expect("the check");
    client
        .ack_configure_and_attach_buffer(toplevel, made.0)
        .expect("the first commit");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    gpu.fixture()
        .pump_until(&mut [client], |f, _| f.census().count(FENCE_WAITS) == 0)
        .expect("the commit applies: the window maps");
    let id = gpu
        .fixture()
        .state()
        .windows()
        .iter()
        .next()
        .expect("a window")
        .0;
    let place = koke_geom::Rect::new(
        koke_geom::Point::new(f64::from(AT.0), f64::from(AT.1)),
        koke_geom::Size::new(f64::from(CLIENT.0), f64::from(CLIENT.1)).expect("a size"),
    )
    .expect("a rect");
    gpu.fixture()
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, place)));
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    assert!(gpu.present(), "a frame is committed");
    gpu.release_host_buffers();
    (toplevel, made)
}

/// A buffer a surface shows keeps its texture although its import goes unused past the idle
/// limit: the surface's handle keeps it in the renderer's table, and the frames still draw it
/// (its known colours, before and after: CXM2-4).
#[test]
fn a_shown_buffer_outlives_its_idle_import() {
    let mut gpu = GpuFixture::new("a_shown_buffer_outlives_its_idle_import");
    let mut client = gpu.fixture().connect().expect("a client");
    let (toplevel, made) = showing_painted(&mut gpu, &mut client);
    let before = gpu.read_output();
    assert!(shows_painted(&before), "the buffer is drawn");

    maintain(&mut gpu, at(0));
    maintain(&mut gpu, at(11));
    let left = imports(&mut gpu);
    // A new scene: the whole output is drawn again.
    gpu.set_output(160, 120, koke_geom::Scale120::ONE);
    assert!(gpu.present(), "a frame is committed");
    gpu.release_host_buffers();
    let after = gpu.read_output();

    assert!(shows_painted(&after), "the frames still draw the buffer");
    assert_eq!(left, (0, 1), "the entry went, the surface's texture stayed");
    client.destroy_toplevel(toplevel).expect("destroyed");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    drop(made);
    gpu.finish();
}

/// CXM2-4: the client destroys the wl_buffer its surface shows (its contents stay the
/// surface's): the import goes with the buffer at the maintenance, and the frames still draw
/// the surface's texture, its known colours.
#[test]
fn a_shown_buffer_destroyed_by_its_client_is_still_drawn() {
    let mut gpu = GpuFixture::new("a_shown_buffer_destroyed_by_its_client_is_still_drawn");
    let mut client = gpu.fixture().connect().expect("a client");
    let (toplevel, made) = showing_painted(&mut gpu, &mut client);
    assert!(shows_painted(&gpu.read_output()), "the buffer is drawn");

    client.destroy_dmabuf(made.0).expect("destroyed");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    maintain(&mut gpu, at(0));
    maintain(&mut gpu, at(11));
    gpu.set_output(160, 120, koke_geom::Scale120::ONE);
    assert!(gpu.present(), "a frame is committed");
    gpu.release_host_buffers();
    assert!(
        shows_painted(&gpu.read_output()),
        "the frames still draw the surface's texture"
    );
    client.destroy_toplevel(toplevel).expect("destroyed");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    drop(made);
    gpu.finish();
}
