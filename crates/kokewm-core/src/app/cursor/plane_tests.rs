// SPDX-License-Identifier: GPL-3.0-or-later
//! What the plane policy reads of the pointer's cursor (m5a-plan C1, m5a-tables 2.2) and the
//! cursor on the cursor planes of the fixture's outputs (C2): the facts of a theme image and
//! of a client's cursor surface, the storage a cursor surface offers the plane, and a cursor
//! across two outputs (L0 and L2). The frames are presented on the DRM presenter over the
//! fake chain, whose cursor plane copies the cursor as Smithay does without
//! `renderer_pixman`, with the recording renderer.

use koke_color::{ScanoutBlock, ScanoutEligibility};
use koke_geom::{OutputFrame, OutputPhysical, Point, Scale120, Size, Transform};
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Format, Fourcc, Modifier};
use smithay::backend::renderer::element::{RenderElement, UnderlyingStorage};
use smithay::output::{Output, PhysicalProperties, Subpixel};
use smithay::utils::{Physical, Rectangle};
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    Primaries, TransferFunction,
};

use super::facts::{CursorTree, TreeBuffer, cursor_facts, scene_cursor_facts, surface_facts};
use crate::elements::overlay::{OverlayCache, output_elements};
use crate::elements::scene::{OutputElement, SceneCursor, SceneSnapshot};
use crate::input::OutputId;
use crate::output::drm::DrmPresenter;
use crate::output::planes::{
    Capture, CursorBuffer, CursorFacts, CursorMisfit, CursorPath, CursorReason, Depth, EncodeFacts,
    FrameFacts, OutputFacts, PlaneSettings, PlaneWish, decide,
};
use crate::output::render_state::{FrameOutcome, OutputRenderState};
use crate::output::{CursorOutcome, NotTakenAt};
use crate::testkit::client::{
    ClientColorManager, ClientImageDescription, ClientSurface, ParamsRequest, ShmContents,
    TestClient,
};
use crate::testkit::fake_cursor::FakeCursorTheme;
use crate::testkit::fake_scanout::{FakePlanes, FakeScanout};
use crate::testkit::fake_scene::FakeOutputScene;
use crate::testkit::fixture::Fixture;
use crate::testkit::memfd::MemfdAllocator;
use crate::testkit::recording::{RecordedOp, RecordingRenderer};
use crate::testkit::tty_journal::{DeviceState, TtyJournal};

/// The largest cursor the fake cursor planes take (A770's, `drm_info`).
const PLANE: i32 = 256;

fn size(w: i32, h: i32) -> Size<i32, OutputPhysical> {
    Size::new(w, h).expect("a valid size")
}

fn scale(wire: u32) -> Scale120 {
    Scale120::from_wire(wire).expect("a valid scale")
}

/// A tree of `mapped` surfaces with a buffer, the first of `kind` and `buffer` pixels shown
/// at `shown` logical pixels.
fn tree(mapped: usize, kind: CursorBuffer, buffer: (i32, i32), shown: (i32, i32)) -> CursorTree {
    CursorTree {
        mapped,
        buffer: (mapped > 0).then_some(TreeBuffer {
            kind,
            color: ScanoutEligibility::Eligible,
            size: size(buffer.0, buffer.1),
            shown,
        }),
    }
}

/// m5a-tables 2.2 from the source side (L0): a cursor surface tree's facts, which the plane
/// policy's table reads: one surface or a tree, its buffer's kind, its size and the size it
/// shows at in physical pixels (its logical size at the output's scale, rounded as the
/// surface's element is).
#[test]
fn the_facts_of_a_cursor_surface_tree() {
    use CursorBuffer::{Dmabuf, ShmArgb8888, ShmOther};
    let surface = |kind, buffer: (i32, i32), shown: (i32, i32)| CursorFacts::Surface {
        tree: false,
        buffer: kind,
        color: ScanoutEligibility::Eligible,
        binary_alpha: false,
        buffer_size: size(buffer.0, buffer.1),
        shown_size: size(shown.0, shown.1),
    };
    let rows: [(&str, CursorTree, u32, CursorFacts); 9] = [
        (
            "no buffer",
            tree(0, ShmArgb8888, (0, 0), (0, 0)),
            120,
            CursorFacts::Hidden,
        ),
        (
            "one shm ARGB8888 surface, unscaled",
            tree(1, ShmArgb8888, (24, 24), (24, 24)),
            120,
            surface(ShmArgb8888, (24, 24), (24, 24)),
        ),
        (
            "a tree",
            tree(2, ShmArgb8888, (24, 24), (24, 24)),
            120,
            CursorFacts::Surface {
                tree: true,
                buffer: ShmArgb8888,
                color: ScanoutEligibility::Eligible,
                binary_alpha: false,
                buffer_size: size(24, 24),
                shown_size: size(24, 24),
            },
        ),
        (
            "XRGB8888",
            tree(1, ShmOther, (24, 24), (24, 24)),
            120,
            surface(ShmOther, (24, 24), (24, 24)),
        ),
        (
            "a dmabuf",
            tree(1, Dmabuf, (24, 24), (24, 24)),
            120,
            surface(Dmabuf, (24, 24), (24, 24)),
        ),
        (
            "a physical-size buffer at 1.5 (fractional-scale, viewporter)",
            tree(1, ShmArgb8888, (36, 36), (24, 24)),
            180,
            surface(ShmArgb8888, (36, 36), (36, 36)),
        ),
        (
            "buffer scale 1 at 1.5: scaled up",
            tree(1, ShmArgb8888, (24, 24), (24, 24)),
            180,
            surface(ShmArgb8888, (24, 24), (36, 36)),
        ),
        (
            "buffer scale 2 at 1: scaled down",
            tree(1, ShmArgb8888, (48, 48), (24, 24)),
            120,
            surface(ShmArgb8888, (48, 48), (24, 24)),
        ),
        (
            "an odd size at 1.25 rounds half away from zero",
            tree(1, ShmArgb8888, (21, 21), (17, 17)),
            150,
            surface(ShmArgb8888, (21, 21), (21, 21)),
        ),
    ];
    for (what, tree, wire, facts) in rows {
        assert_eq!(surface_facts(&tree, scale(wire)), facts, "{what}");
    }
}

/// A fixture (one 1280x800 output at scale 1) that draws the fake theme at size 24, with a
/// client whose window is at the origin, the pointer on it at (10, 20).
pub(super) fn on_window() -> (Fixture, TestClient) {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture
        .state_mut()
        .use_cursor_images(Box::new(FakeCursorTheme::with(&["default"])), 24);
    let mut client = fixture.connect().expect("a client");
    fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    fixture.pointer_at(10.0, 20.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    (fixture, client)
}

fn output_frame(wire: u32) -> OutputFrame {
    let (w, h) = (1280 * wire / 120, 800 * wire / 120);
    let side = |v: u32| i32::try_from(v).expect("a mode side");
    OutputFrame::new(
        Point::new(0, 0),
        Size::new(side(w), side(h)).expect("a valid size"),
        scale(wire),
        Transform::Normal,
    )
    .expect("a valid output frame")
}

/// The cursor's facts on the fixture's first output.
fn facts(fixture: &mut Fixture) -> CursorFacts {
    let id = fixture.output_id();
    let frame = fixture.state().output_frame(id).expect("the output");
    let cursor = fixture.state_mut().scene_cursor(id);
    cursor_facts(cursor.as_ref(), frame.scale())
}

/// The facts of the pointer's cursor (L2): a theme image made for the output's scale, a
/// client's cursor surface with its buffer and the size it shows at, and none while hidden.
#[test]
fn the_facts_of_the_pointers_cursor() {
    let (mut fixture, mut client) = on_window();
    assert_eq!(
        facts(&mut fixture),
        CursorFacts::Theme {
            size: size(24, 24),
            binary_alpha: false,
        }
    );
    fixture.change_output(output_frame(180));
    fixture.pointer_at(10.0, 20.0);
    assert_eq!(
        facts(&mut fixture),
        CursorFacts::Theme {
            size: size(36, 36),
            binary_alpha: false,
        },
        "made for 1.5"
    );

    fixture.change_output(output_frame(120));
    fixture.pointer_at(10.0, 20.0);
    client
        .set_cursor_surface((16, 16), (3, 5))
        .expect("a cursor surface");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        facts(&mut fixture),
        CursorFacts::Surface {
            tree: false,
            buffer: CursorBuffer::ShmArgb8888,
            color: ScanoutEligibility::Eligible,
            binary_alpha: false,
            buffer_size: size(16, 16),
            shown_size: size(16, 16),
        }
    );
    fixture.change_output(output_frame(180));
    fixture.pointer_at(10.0, 20.0);
    assert_eq!(
        facts(&mut fixture),
        CursorFacts::Surface {
            tree: false,
            buffer: CursorBuffer::ShmArgb8888,
            color: ScanoutEligibility::Eligible,
            binary_alpha: false,
            buffer_size: size(16, 16),
            shown_size: size(24, 24),
        },
        "a buffer of scale 1 at 1.5"
    );

    client.hide_cursor().expect("hidden");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(facts(&mut fixture), CursorFacts::Hidden);
}

/// The cursor's element on `id`, offered to the plane, with the storage it offers: the
/// client buffer's `wl_buffer` id, `None` without storage.
fn offered_storage(fixture: &mut Fixture, id: OutputId) -> Option<u32> {
    use smithay::reexports::wayland_server::Resource as _;
    let frame = fixture.state().output_frame(id).expect("the output");
    let scene = SceneSnapshot {
        cursor: fixture.state_mut().scene_cursor(id),
        ..SceneSnapshot::default()
    };
    let mut renderer = RecordingRenderer::new();
    let mut cache = OverlayCache::new();
    cache.offer_cursor_plane(true);
    let placed = output_elements(&mut renderer, &scene, &frame, &mut cache).expect("elements");
    let Some(cursor @ OutputElement::Cursor(_)) = placed.elements.first() else {
        panic!("the cursor first: {:?}", placed.elements);
    };
    match cursor.underlying_storage(&mut renderer) {
        Some(UnderlyingStorage::Wayland(buffer)) => Some(buffer.id().protocol_id()),
        Some(UnderlyingStorage::Memory(_)) => panic!("a surface's storage is its buffer"),
        None => None,
    }
}

/// A client's cursor surface offers the plane its shm buffer while it shows the buffer
/// one pixel per physical pixel, and nothing once it shows it scaled (Smithay's copy would
/// put the unscaled buffer on the plane).
#[test]
fn a_cursor_surface_offers_its_buffer_only_unscaled() {
    let (mut fixture, mut client) = on_window();
    client
        .set_cursor_surface((16, 16), (3, 5))
        .expect("a cursor surface");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let id = fixture.output_id();
    assert!(offered_storage(&mut fixture, id).is_some(), "at scale 1");

    fixture.change_output(output_frame(180));
    fixture.pointer_at(10.0, 20.0);
    assert_eq!(offered_storage(&mut fixture, id), None, "scaled at 1.5");
}

/// B1-1: a cursor surface offers the plane its shm buffer only while its rows are packed as
/// Smithay's copy into the cursor's buffer reads them, `width * 4` bytes of ARGB8888 each
/// (`copy_element_to_cursor_bo` copies `stride` bytes a row: a padded row would show its
/// padding as pixels, and a row longer than the plane buffer's would index past it, a panic
/// any client could cause). Where the buffer starts in its pool does not matter.
#[test]
fn a_cursor_surface_offers_its_buffer_only_with_packed_rows() {
    let rows: [(&str, ShmContents, bool); 4] = [
        ("packed", sparse(0, 64), true),
        ("packed, 12 bytes into the pool", sparse(12, 64), true),
        ("padded to 128 bytes", sparse(0, 128), false),
        ("rows of 1 MiB", sparse(0, 1 << 20), false),
    ];
    for (what, contents, offered) in rows {
        let (mut fixture, mut client) = on_window();
        client
            .set_cursor_surface_with(contents, (3, 5))
            .expect("a cursor surface");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let id = fixture.output_id();
        assert_eq!(
            offered_storage(&mut fixture, id).is_some(),
            offered,
            "{what}"
        );
    }
}

/// A 16x16 ARGB8888 buffer `offset` bytes into its pool, rows of `stride` bytes.
fn sparse(offset: i32, stride: i32) -> ShmContents {
    ShmContents::SparseAt {
        width: 16,
        height: 16,
        offset,
        stride,
    }
}

/// One output's render state on the fake chain, whose cursor plane takes a cursor of at
/// most [`PLANE`] as Smithay copies it.
pub(super) struct PlaneOutput {
    pub(super) state: OutputRenderState<FakeOutputScene, DrmPresenter<FakeScanout<MemfdAllocator>>>,
    pub(super) renderer: RecordingRenderer,
    pub(super) frame: OutputFrame,
    /// The setting that allows the cursor plane (on unless a test turns it off).
    pub(super) cursor_plane: bool,
}

impl PlaneOutput {
    pub(super) fn new(frame: OutputFrame) -> Self {
        let output = Output::new(
            "cursor-plane".into(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "kokeWM".into(),
                model: "test".into(),
                serial_number: String::new(),
            },
        );
        let formats = FormatSet::from_iter([Format {
            code: Fourcc::Xrgb8888,
            modifier: Modifier::Linear,
        }]);
        let state = OutputRenderState::new(
            output,
            frame,
            FakeOutputScene::new(frame.mode_size()),
            |output| {
                let mut chain = FakeScanout::new(
                    output,
                    MemfdAllocator::new(),
                    formats,
                    TtyJournal::new(),
                    DeviceState::new(),
                );
                chain.set_planes(FakePlanes {
                    cursor: true,
                    ..FakePlanes::default()
                });
                chain.copy_cursor_like_smithay((PLANE, PLANE).into());
                DrmPresenter::new(chain)
            },
        );
        Self {
            state,
            renderer: RecordingRenderer::new(),
            frame,
            cursor_plane: true,
        }
    }

    /// The plane policy's wish for `scene`'s next frame.
    fn wish(&self, scene: &SceneSnapshot) -> PlaneWish {
        let output = OutputFacts {
            encode: EncodeFacts::of(self.state.encode()),
            lut: None,
            depth: Depth::Bits8,
            transform: self.frame.transform(),
            capture: Capture::None,
            indicator: false,
            locked: false,
            cursor_plane: Some(size(PLANE, PLANE)),
            cursor_plane_hdr_verified: false,
            cursor_rest: self.state.cursor_rest(),
            cursor_throttled: false,
            settings: PlaneSettings {
                direct: true,
                overlay: true,
                rgb10: false,
                hdr10: false,
                cursor_plane: self.cursor_plane,
                hdr_cursor_plane: false,
            },
        };
        let frame = FrameFacts {
            framebuffer_effect: false,
            post_pass: false,
            cursor: scene_cursor_facts(scene, self.frame.scale()),
            cursor_corrected: false,
            cursor_decoration: scene
                .cursor_decoration
                .as_ref()
                .is_some_and(|d| !d.replaces),
            primary_candidate: None,
            overlay_candidates: Vec::new(),
        };
        decide(&output, &frame)
    }

    /// Presents `scene` with the policy's flags and flips a queued frame: the wish, where the
    /// cursor showed, and the cursor regions the renderer drew.
    pub(super) fn present(
        &mut self,
        scene: &SceneSnapshot,
    ) -> (PlaneWish, CursorOutcome, Vec<Rectangle<i32, Physical>>) {
        let wish = self.wish(scene);
        let drawn = self.renderer.frames().len();
        let outcome = self
            .state
            .present(&mut self.renderer, scene, wish.flags)
            .expect("a present");
        let FrameOutcome::Queued { planes, .. } = outcome else {
            panic!("a frame: {outcome:?}");
        };
        self.state
            .presenter_mut()
            .flipped()
            .expect("a flip")
            .expect("the queued frame flipped");
        let cursors = self.renderer.frames()[drawn..]
            .iter()
            .flat_map(|f| &f.ops)
            .filter_map(|op| match op {
                RecordedOp::BeginCursor { region } => Some(*region),
                _ => None,
            })
            .collect();
        (wish, planes.cursor, cursors)
    }

    /// Presents the unchanged `scene` until no buffer is left to redraw.
    pub(super) fn settle(&mut self, scene: &SceneSnapshot) {
        for _ in 0..8 {
            let wish = self.wish(scene);
            match self
                .state
                .present(&mut self.renderer, scene, wish.flags)
                .expect("a present")
            {
                FrameOutcome::Queued { .. } => {
                    self.state
                        .presenter_mut()
                        .flipped()
                        .expect("a flip")
                        .expect("the queued frame flipped");
                }
                _ => return,
            }
        }
        panic!("the output did not settle in 8 frames");
    }

    pub(super) fn on_plane(&mut self) -> Option<Rectangle<i32, Physical>> {
        self.state.presenter_mut().chain().on_screen_cursor()
    }
}

/// Where `scene`'s cursor shows on the output of `frame`: its theme image's snapped corner
/// and size.
fn cursor_rect(scene: &SceneSnapshot, frame: &OutputFrame) -> Rectangle<i32, Physical> {
    let Some(SceneCursor::Image(image)) = &scene.cursor else {
        panic!("a theme cursor: {:?}", scene.cursor);
    };
    let at = frame.snap(image.loc).expect("on the output");
    Rectangle::new(
        (at.x(), at.y()).into(),
        (image.size.w(), image.size.h()).into(),
    )
}

/// A client's cursor surface goes on the plane as its own shm buffer (the copy of
/// Smithay's fast path, without `renderer_pixman`), not drawn; scaled at 1.5, it is
/// composited (`Scaled`).
#[test]
fn a_cursor_surface_is_on_the_plane_while_it_is_unscaled() {
    let (mut fixture, mut client) = on_window();
    client
        .set_cursor_surface((16, 16), (3, 5))
        .expect("a cursor surface");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let id = fixture.output_id();

    let frame = fixture.state().output_frame(id).expect("the output");
    let mut output = PlaneOutput::new(frame);
    let scene = fixture.state_mut().scene_for(id);
    let (wish, cursor, drawn) = output.present(&scene);
    assert_eq!(wish.cursor.path, CursorPath::Plane);
    assert_eq!(cursor, CursorOutcome::OnPlane);
    assert!(drawn.is_empty(), "not drawn: {drawn:?}");
    assert_eq!(
        output.on_plane(),
        Some(Rectangle::new((7, 15).into(), (16, 16).into()))
    );

    fixture.change_output(output_frame(180));
    fixture.pointer_at(10.0, 20.0);
    let frame = fixture.state().output_frame(id).expect("the output");
    let mut output = PlaneOutput::new(frame);
    let scene = fixture.state_mut().scene_for(id);
    let (wish, cursor, drawn) = output.present(&scene);
    assert_eq!(
        wish.cursor.reason,
        CursorReason::Misfit(CursorMisfit::Scaled)
    );
    assert_eq!(cursor, CursorOutcome::NotOffered);
    assert_eq!(drawn.len(), 1, "drawn once");
    assert_eq!(output.on_plane(), None);
}

/// B1-1 (L2): the policy offers a cursor surface whose rows are padded (its facts do not
/// read the stride), the cursor plane does not take it (at `Copy`: it offers no storage to
/// copy), and the same draw composites it, once: one frame, no other.
#[test]
fn a_cursor_surface_with_padded_rows_is_composited_by_the_same_draw() {
    let (mut fixture, mut client) = on_window();
    client
        .set_cursor_surface_with(sparse(0, 128), (3, 5))
        .expect("a cursor surface");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let id = fixture.output_id();

    let frame = fixture.state().output_frame(id).expect("the output");
    let mut output = PlaneOutput::new(frame);
    let scene = fixture.state_mut().scene_for(id);
    let frames = output.renderer.frames().len();
    let (wish, cursor, drawn) = output.present(&scene);
    assert_eq!(wish.cursor.path, CursorPath::Plane);
    assert_eq!(cursor, CursorOutcome::NotTaken(NotTakenAt::Copy));
    assert_eq!(drawn, [Rectangle::new((7, 15).into(), (16, 16).into())]);
    assert_eq!(output.renderer.frames().len(), frames + 1, "one frame");
    assert_eq!(output.on_plane(), None);
}

/// C2 (m5a-plan 4.4): a cursor across two outputs (1.5 and 1) is on the cursor plane of
/// each, each with its own image (36 and 24 pixels), and neither draws it: each part shows
/// once. With the left output in HDR, that one composites its part and the right one keeps
/// its plane.
#[test]
fn a_cursor_across_two_outputs_is_on_the_plane_of_each() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    fixture
        .state_mut()
        .use_cursor_images(Box::new(FakeCursorTheme::with(&["default"])), 24);
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    fixture.pointer_at(1281.0, 100.0);

    let mut outputs: Vec<(PlaneOutput, SceneSnapshot)> = [left, right]
        .into_iter()
        .map(|id| {
            let frame = fixture.state().output_frame(id).expect("the output");
            let scene = fixture.state_mut().scene_for(id);
            (PlaneOutput::new(frame), scene)
        })
        .collect();
    let sizes: Vec<i32> = outputs
        .iter()
        .map(|(output, scene)| cursor_rect(scene, &output.frame).size.w)
        .collect();
    assert_eq!(sizes, [36, 24], "each output's own image");
    for (output, scene) in &mut outputs {
        let (wish, cursor, drawn) = output.present(scene);
        assert_eq!(wish.cursor.path, CursorPath::Plane);
        assert_eq!(cursor, CursorOutcome::OnPlane);
        assert!(drawn.is_empty(), "{drawn:?}");
        let rect = cursor_rect(scene, &output.frame);
        assert_eq!(output.on_plane(), Some(rect));
    }

    let hdr = koke_color::OutputColor::Hdr10 {
        reference_white: koke_color::Nits::new(203.0).expect("a luminance"),
        display: koke_color::DisplayLuminance {
            peak: koke_color::Nits::new(1107.1).expect("a luminance"),
            max_frame_average: koke_color::Nits::new(972.2).expect("a luminance"),
            min: koke_color::Nits::new(0.1064).expect("a luminance"),
        },
    };
    let next = outputs[0].0.state.color_epoch().next();
    outputs[0].0.state.set_color(&hdr, next);
    let (left_output, left_scene) = &mut outputs[0];
    let (wish, cursor, drawn) = left_output.present(left_scene);
    assert_eq!(wish.cursor.reason, CursorReason::HdrOutput);
    assert_eq!(cursor, CursorOutcome::NotOffered);
    assert_eq!(drawn, [cursor_rect(left_scene, &left_output.frame)]);
    assert_eq!(left_output.on_plane(), None);
    let (right_output, right_scene) = &mut outputs[1];
    assert_eq!(
        right_output.on_plane(),
        Some(cursor_rect(right_scene, &right_output.frame)),
        "the right output's plane keeps it"
    );
}

/// The description of `tf` on `primaries`, made by a creator of `manager`.
fn described(
    client: &mut TestClient,
    manager: ClientColorManager,
    tf: TransferFunction,
    primaries: Primaries,
) -> ClientImageDescription {
    let creator = client.create_params(manager).expect("a creator");
    for request in [
        ParamsRequest::TfNamed(tf.into()),
        ParamsRequest::PrimariesNamed(primaries.into()),
    ] {
        client.params(creator, request).expect("a request");
    }
    client.create_from_params(creator).expect("a create")
}

/// m5b-plan W5 (3 の 23, ADR-029 decision 27, PR-20): the cursor plane gets the value a
/// window's surface is judged by. A cursor surface of PQ on BT.2020 is composited
/// (`Misfit(Ineligible(ColorManaged))`), drawn once in the frame; of gamma 2.2 on sRGB's
/// primaries (the blend space's identity) or untagged again it is on the plane.
#[test]
fn a_color_managed_cursor_surface_is_composited_and_an_identity_one_is_on_the_plane() {
    let (mut fixture, mut client) = on_window();
    let manager = client.bind_color_manager(2).expect("a manager");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .set_cursor_surface((16, 16), (3, 5))
        .expect("a cursor surface");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let color = client
        .get_color_surface(manager, ClientSurface::Cursor)
        .expect("a color object");
    let pq = described(
        &mut client,
        manager,
        TransferFunction::St2084Pq,
        Primaries::Bt2020,
    );
    let gamma22 = described(
        &mut client,
        manager,
        TransferFunction::Gamma22,
        Primaries::Srgb,
    );
    let id = fixture.output_id();
    let frame = fixture.state().output_frame(id).expect("the output");
    let at = Rectangle::new((7, 15).into(), (16, 16).into());

    client.set_surface_description(color, pq, 0).expect("a set");
    client
        .commit_surface(ClientSurface::Cursor)
        .expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let mut output = PlaneOutput::new(frame);
    let scene = fixture.state_mut().scene_for(id);
    let (wish, cursor, drawn) = output.present(&scene);
    assert_eq!(
        wish.cursor.reason,
        CursorReason::Misfit(CursorMisfit::Ineligible(ScanoutBlock::ColorManaged))
    );
    assert_eq!(cursor, CursorOutcome::NotOffered);
    assert_eq!(drawn, [at], "drawn once");
    assert_eq!(output.on_plane(), None);

    for (what, set) in [("gamma 2.2 on sRGB", true), ("untagged again", false)] {
        if set {
            client
                .set_surface_description(color, gamma22, 0)
                .expect("a set");
        } else {
            client.unset_surface_description(color).expect("an unset");
        }
        client
            .commit_surface(ClientSurface::Cursor)
            .expect("a commit");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let mut output = PlaneOutput::new(frame);
        let scene = fixture.state_mut().scene_for(id);
        let (wish, cursor, drawn) = output.present(&scene);
        assert_eq!(wish.cursor.path, CursorPath::Plane, "{what}");
        assert_eq!(cursor, CursorOutcome::OnPlane, "{what}");
        assert!(drawn.is_empty(), "{what}: {drawn:?}");
        assert_eq!(output.on_plane(), Some(at), "{what}");
    }
}
