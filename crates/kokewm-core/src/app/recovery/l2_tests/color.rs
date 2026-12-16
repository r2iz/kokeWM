// SPDX-License-Identifier: GPL-3.0-or-later
//! m5b-plan E2 at L2 (4.10, 2.1 の 14; ADR-021, ADR-029): device losses with a
//! color-managed window (PQ on BT.2020), a YCbCr window (an NV12 dmabuf) and a full-screen PQ
//! window on the screen, over the rig's fake device and KMS chains. The colors are the CPU's
//! and stay through a loss of the GPU alone: the descriptions' ledger and identities, the
//! surfaces' plans, nothing told to the client (no description event, no
//! `preferred_changed2`, no output description change), and the YCbCr buffer is not released
//! early; the new generation imports the YCbCr buffer again and draws the three in color.
//! A new device whose formats lose the YCbCr pair gives up with `FormatsChanged`, before
//! anything is replaced.

use koke_gpu::{DeviceEpoch, GpuError};
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Format, Fourcc, Modifier};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    Primaries, TransferFunction,
};

use super::{Factory, LostCause, OUTPUTS, RecoveryError, RecoveryStep, Rig};
use crate::app::census_keys::{COLOR_IMAGE_DESCRIPTIONS, COLOR_SURFACE_PLANS};
use crate::app::color::surface_color_plan;
use crate::testkit::client::{
    ClientBuffer, ClientColorFeedback, ClientImageDescription, DmabufCreate, DmabufSpec,
    DmabufSpecPlane, ImageDescriptionEvent, ParamsRequest, PreferredEvent, ShmContents, TestClient,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::recording::RecordedOp;

/// The rebuilds of the color scene (2.1 の 14).
const REBUILDS: u64 = 100;
const PERCEPTUAL: u32 = 0;
/// The size of the NV12 buffer.
const YUV: (u32, u32) = (64, 48);
/// The second output, which the full-screen window covers.
const SECOND: &str = "fixture-2";

/// What the dmabuf global offers and every generation renders and samples: XRGB8888 and
/// NV12, LINEAR.
fn color_formats() -> FormatSet {
    [Fourcc::Xrgb8888, Fourcc::Nv12]
        .into_iter()
        .map(|code| Format {
            code,
            modifier: Modifier::Linear,
        })
        .collect()
}

/// The client's side of the color scene.
struct ColorScene {
    yuv_buffer: ClientBuffer,
    /// The PQ description, and the preferred description of the PQ window.
    descriptions: [ClientImageDescription; 2],
    feedback: ClientColorFeedback,
}

/// What the scene's colors are, as the compositor holds them and as the client was told.
#[derive(Clone, Debug, PartialEq)]
struct ColorFacts {
    /// Each window's surface plan: its revision and its description's 64-bit identity.
    plans: Vec<Option<(u64, Option<u64>)>>,
    descriptions: Vec<Vec<ImageDescriptionEvent>>,
    preferred: Vec<PreferredEvent>,
    /// The descriptions in the ledger and the surfaces with a plan.
    counted: (u64, u64),
}

/// A described PQ window of shm, a window of an NV12 dmabuf, and a PQ window full screen on
/// the second output, of one client of a fixture that offers NV12; the PQ window has a
/// feedback object, and the client a color object of each output.
fn color_rig() -> (Rig, ColorScene) {
    let mut fixture = Fixture::with_outputs(&OUTPUTS).expect("a fixture");
    let device = fixture.dmabuf_main_device();
    fixture
        .advertise_dmabuf(device, &color_formats())
        .expect("the formats");
    let mut client = fixture.connect().expect("a client");
    let manager = client.bind_color_manager(2).expect("a color manager");
    let creator = client.create_params(manager).expect("a creator");
    for request in [
        ParamsRequest::TfNamed(TransferFunction::St2084Pq.into()),
        ParamsRequest::PrimariesNamed(Primaries::Bt2020.into()),
    ] {
        client.params(creator, request).expect("a request");
    }
    let pq = client.create_from_params(creator).expect("a description");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let pq_window = fixture.map_toplevel(&mut client).expect("the PQ window");
    let color = client
        .get_color_surface(manager, pq_window)
        .expect("a color object");
    client
        .set_surface_description(color, pq, PERCEPTUAL)
        .expect("a set");
    client.commit(pq_window).expect("the description");

    let yuv_window = client.create_toplevel().expect("the YCbCr window");
    fixture.roundtrip(&mut client).expect("configured");
    let yuv_buffer = nv12(&mut fixture, &mut client);
    client
        .ack_configure_and_attach_buffer(yuv_window, yuv_buffer)
        .expect("the NV12 commit");

    let full = client.create_toplevel().expect("the full-screen window");
    client.set_fullscreen_on(full, SECOND).expect("full screen");
    fixture.roundtrip(&mut client).expect("configured");
    let configure = client.last_configure(full).expect("a configure");
    assert!(configure.fullscreen, "{configure:?}");
    let full_color = client
        .get_color_surface(manager, full)
        .expect("a color object");
    client
        .set_surface_description(full_color, pq, PERCEPTUAL)
        .expect("a set");
    let (width, height) = configure.size;
    client
        .ack_configure_and_attach_shm(full, ShmContents::White { width, height })
        .expect("the full-screen commit");

    let feedback = client
        .get_color_feedback(manager, pq_window)
        .expect("a feedback");
    let preferred = client.get_preferred(feedback, false).expect("preferred");
    for output in 0..OUTPUTS.len() {
        client
            .get_color_output(manager, output)
            .expect("a color output");
    }
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.settle(&mut [&mut client]).expect("settled");
    client.take_output_color_log();

    let rig = Rig::on(
        fixture,
        client,
        pq_window,
        Factory {
            formats: color_formats(),
        },
    );
    let scene = ColorScene {
        yuv_buffer,
        descriptions: [pq, preferred],
        feedback,
    };
    (rig, scene)
}

/// An NV12 dmabuf of `client`'s in a memfd that is ready at once, both planes in one buffer
/// object.
fn nv12(fixture: &mut Fixture, client: &mut TestClient) -> ClientBuffer {
    let (w, h) = YUV;
    let fd = rustix::fs::memfd_create("l2-nv12", rustix::fs::MemfdFlags::CLOEXEC).expect("a memfd");
    rustix::fs::ftruncate(&fd, u64::from(w * h * 2)).expect("its size");
    let spec = DmabufSpec {
        width: w as i32,
        height: h as i32,
        fourcc: Fourcc::Nv12 as u32,
        modifier: u64::from(Modifier::Linear),
        planes: vec![
            DmabufSpecPlane {
                fd: fd.try_clone().expect("dup the plane fd"),
                offset: 0,
                stride: w,
            },
            DmabufSpecPlane {
                fd,
                offset: w * h,
                stride: w,
            },
        ],
    };
    let buffer = client
        .create_dmabuf_with(spec, DmabufCreate::Immediate)
        .expect("an NV12 dmabuf");
    fixture.roundtrip(client).expect("a roundtrip");
    buffer
}

/// The surfaces of the fixture's windows, in the order they mapped.
fn window_surfaces(rig: &Rig) -> Vec<WlSurface> {
    rig.fixture
        .state()
        .windows()
        .iter()
        .map(|(_, record)| {
            record
                .window()
                .toplevel()
                .expect("a Wayland toplevel")
                .wl_surface()
                .clone()
        })
        .collect()
}

impl ColorScene {
    fn facts(&self, rig: &mut Rig) -> ColorFacts {
        rig.fixture
            .roundtrip(&mut rig.client)
            .expect("no protocol error");
        let plans = window_surfaces(rig)
            .iter()
            .map(|surface| {
                surface_color_plan(surface).map(|plan| {
                    (
                        plan.revision.get(),
                        plan.description.as_ref().map(|d| d.wide_identity()),
                    )
                })
            })
            .collect();
        let census = rig.census();
        ColorFacts {
            plans,
            descriptions: self
                .descriptions
                .iter()
                .map(|&d| rig.client.image_description_events(d).to_vec())
                .collect(),
            preferred: rig.client.preferred_events(self.feedback).to_vec(),
            counted: (
                census.count(COLOR_IMAGE_DESCRIPTIONS),
                census.count(COLOR_SURFACE_PLANS),
            ),
        }
    }
}

/// The NV12 imports and the draws in color of the current generation's renderer so far.
fn yuv_imports_and_color_draws(rig: &mut Rig) -> (usize, usize) {
    let imports = rig
        .backend
        .generation
        .renderer
        .resource_ops()
        .iter()
        .filter(|op| {
            matches!(op, RecordedOp::ImportDmabuf { format, .. } if format.code == Fourcc::Nv12)
        })
        .count();
    let draws = rig
        .backend
        .generation
        .renderer
        .take_frames()
        .iter()
        .flat_map(|frame| &frame.ops)
        .filter(|op| matches!(op, RecordedOp::SurfaceColor { .. }))
        .count();
    (imports, draws)
}

/// E2 (2.1 の 14, 4.10's table): a hundred rebuilds with the three color windows on the
/// screen, half after a loss at a frame's finish and half injected. After each, one frame
/// per output of the new device: it imports the NV12 buffer again and draws the three
/// windows in color; the colors are as before the first loss (plans, ledger, identities),
/// the client was told nothing (no description event, no `preferred_changed2`, no output
/// description change), the NV12 buffer is not released, and once the frames complete the
/// census is back at its baseline.
#[test]
fn a_hundred_rebuilds_keep_the_colors_and_tell_the_clients_nothing() {
    let (mut rig, scene) = color_rig();
    let pq_output = rig.toplevel_output();
    rig.present_all();
    rig.settle();
    let first = yuv_imports_and_color_draws(&mut rig);
    assert_eq!(first.0, 1, "the NV12 buffer is imported");
    assert!(
        first.1 >= 3,
        "the three windows are drawn in color: {first:?}"
    );
    let facts = scene.facts(&mut rig);
    assert!(
        facts.plans.iter().all(Option::is_some),
        "every window has a plan: {facts:?}"
    );
    assert!(
        matches!(facts.descriptions[0][..], [ImageDescriptionEvent::Ready2(id)] if id != 0),
        "{facts:?}"
    );
    let baseline = rig.census();

    for n in 1..=REBUILDS {
        let step = if n % 2 == 0 {
            rig.client
                .rewrite(rig.toplevel, [0, 0, 8, 8])
                .expect("a damaged commit");
            rig.fixture.roundtrip(&mut rig.client).expect("a roundtrip");
            rig.backend.generation.renderer.lose_at_finish(1);
            match rig.present(pq_output) {
                Err(GpuError::DeviceLost) => {}
                other => panic!("rebuild {n}: the loss is not detected: {other:?}"),
            }
            rig.lost(LostCause::Detected)
        } else {
            rig.backend.generation.gpu.lose();
            rig.lost(LostCause::Injected)
        };
        assert_eq!(step, RecoveryStep::Rebuild, "rebuild {n}");
        let rebuilt = rig.rebuild();
        assert_eq!(rebuilt.epoch, DeviceEpoch::new(n));
        assert_eq!(rebuilt.devices, 1, "rebuild {n}");
        assert!(
            !rig.client.is_dmabuf_released(scene.yuv_buffer),
            "rebuild {n}: the NV12 buffer is kept"
        );

        rig.present_all();
        let (imports, draws) = yuv_imports_and_color_draws(&mut rig);
        assert_eq!(imports, 1, "rebuild {n}: the NV12 buffer is imported again");
        assert!(draws >= 3, "rebuild {n}: drawn in color ({draws})");
        rig.settle();
        assert_eq!(rig.recovery.deadline(), None, "rebuild {n}: flipped");
        assert_eq!(scene.facts(&mut rig), facts, "rebuild {n}: the colors");
        assert!(
            rig.client.take_output_color_log().is_empty(),
            "rebuild {n}: no output description change"
        );
        assert!(
            !rig.client.is_dmabuf_released(scene.yuv_buffer),
            "rebuild {n}: the NV12 buffer is still shown"
        );
        assert_eq!(rig.census(), baseline, "rebuild {n}");
    }
    assert!(
        rig.backend.data.lost.is_empty(),
        "{:?}",
        rig.backend.data.lost
    );
}

/// E2 (4.10's start-up check row, ADR-029 decision 38): a new device whose formats lose the
/// NV12 pair (its YCbCr check failed) gives up the rebuild with `FormatsChanged` before
/// anything is replaced: every output keeps its scene of the lost generation, and the colors
/// and the client's side are as they were.
#[test]
fn a_new_device_without_the_ycbcr_pair_gives_up_with_formats_changed() {
    let (mut rig, scene) = color_rig();
    rig.present_all();
    rig.settle();
    let facts = scene.facts(&mut rig);
    rig.factory.formats = super::render_formats();

    rig.backend.generation.gpu.lose();
    assert_eq!(rig.lost(LostCause::Injected), RecoveryStep::Rebuild);
    let given_up = rig.recovery.run_pending(&mut rig.backend, &mut rig.factory);

    assert!(
        matches!(given_up, Err(RecoveryError::FormatsChanged)),
        "{given_up:?}"
    );
    assert_eq!(
        rig.backend.epoch,
        DeviceEpoch::FIRST,
        "nothing was installed"
    );
    assert_eq!(rig.backend.redraws, 0);
    assert_eq!(scene.facts(&mut rig), facts);
    assert!(rig.client.take_output_color_log().is_empty());
    assert!(!rig.client.is_dmabuf_released(scene.yuv_buffer));
}
