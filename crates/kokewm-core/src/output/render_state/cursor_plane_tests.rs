// SPDX-License-Identifier: GPL-3.0-or-later
//! The cursor plane through the render state (m5a-plan C1 and C2, 4.4, P1; L2): the plane
//! policy's wish for each frame (`output::planes::decide` on the facts of the frame's theme
//! cursor and the output's rest) is presented on the DRM presenter over
//! the fake chain, whose cursor plane copies the cursor as Smithay does without
//! `renderer_pixman`, with the recording renderer. In every frame the cursor shows exactly
//! once: on the plane, or drawn into the frame's cursor tile.

use std::rc::Rc;

use koke_color::{DisplayLuminance, Nits, OutputColor};
use koke_geom::{GlobalLogical, OutputFrame, Point, Rect, Scale120, Size, Transform};
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Format, Fourcc, Modifier};
use smithay::backend::renderer::Color32F;
use smithay::output::{Output, PhysicalProperties, Subpixel};
use smithay::utils::{Physical, Rectangle};

use super::{CursorPlaneOffer, FrameOutcome, OutputRenderState};
use crate::backend::nested::window::CommitPlan;
use crate::elements::scene::{
    OverlayKey, SceneCursor, SceneImage, SceneOverlay, SceneSnapshot, SceneSolid,
};
use crate::output::capture::{CaptureDest, CaptureEncode, CaptureImageKey, HostFormat, HostPixels};
use crate::output::drm::DrmPresenter;
use crate::output::planes::{
    Capture, CursorFacts, CursorPath, CursorReason, Depth, EncodeFacts, FrameFacts, OutputFacts,
    PlaneSettings, PlaneWish, decide,
};
use crate::output::{CursorOutcome, NotTakenAt, PlaneFlags};
use crate::testkit::fake_scanout::{FakePlanes, FakeScanout, PlaneRefusal};
use crate::testkit::fake_scene::FakeOutputScene;
use crate::testkit::memfd::MemfdAllocator;
use crate::testkit::recording::{RecordedOp, RecordingRenderer};
use crate::testkit::tty_journal::{DeviceState, TtyJournal};

type Chain = FakeScanout<MemfdAllocator>;
type State = OutputRenderState<FakeOutputScene, DrmPresenter<Chain>>;

const W: i32 = 64;
const H: i32 = 48;
/// The largest cursor the fake's cursor plane takes.
const PLANE: (i32, i32) = (32, 32);
/// The cursor's image: 4x4 pixels.
const CURSOR: i32 = 4;
/// How many presents an unchanged output may take to settle.
const SETTLE_FRAMES: usize = 8;

fn output() -> Output {
    Output::new(
        "cursor-plane-test".into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "kokeWM".into(),
            model: "test".into(),
            serial_number: String::new(),
        },
    )
}

fn frame(transform: Transform) -> OutputFrame {
    OutputFrame::new(
        Point::new(0, 0),
        Size::new(W, H).expect("a valid size"),
        Scale120::ONE,
        transform,
    )
    .expect("a valid output frame")
}

fn logical(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a valid size")).expect("a rect")
}

fn phys(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

/// DP-2's HDR10, SDR white at 203 cd/m².
fn pq_color() -> OutputColor {
    let nits = |v| Nits::new(v).expect("a luminance");
    OutputColor::Hdr10 {
        reference_white: nits(203.0),
        display: DisplayLuminance {
            peak: nits(1107.1),
            max_frame_average: nits(972.2),
            min: nits(0.1064),
        },
    }
}

/// The scene of every test: a gray background over the whole output, in `shade`, and the
/// cursor's 4x4 theme image with its corner at (`x`, 6).
struct Scene {
    pixels: Rc<[u8]>,
    x: f64,
    shade: f32,
    captures: Vec<CaptureEncode>,
}

impl Scene {
    fn new() -> Self {
        Self {
            pixels: vec![200; (CURSOR * CURSOR * 4) as usize].into(),
            x: 10.0,
            shade: 0.5,
            captures: Vec::new(),
        }
    }

    fn snapshot(&self) -> SceneSnapshot {
        SceneSnapshot {
            overlays: vec![SceneOverlay::Solid(SceneSolid {
                key: OverlayKey(1),
                rect: logical(0.0, 0.0, f64::from(W), f64::from(H)),
                color: Color32F::new(self.shade, self.shade, self.shade, 1.0),
            })],
            cursor: Some(SceneCursor::Image(SceneImage {
                key: OverlayKey(2),
                pixels: Rc::clone(&self.pixels),
                size: Size::new(CURSOR, CURSOR).expect("a valid size"),
                loc: Point::new(self.x, 6.0),
            })),
            captures: self.captures.clone(),
            ..SceneSnapshot::default()
        }
    }

    /// Where the cursor shows on the output.
    fn cursor_rect(&self) -> Rectangle<i32, Physical> {
        phys(self.x as i32, 6, CURSOR, CURSOR)
    }
}

/// The facts of `scene`'s cursor, a theme image here (`app::cursor::facts::cursor_facts` reads a
/// client's cursor surface too; its tests are `app::cursor`'s).
fn theme_facts(scene: &SceneSnapshot) -> CursorFacts {
    match &scene.cursor {
        None => CursorFacts::Hidden,
        Some(SceneCursor::Image(image)) => CursorFacts::Theme {
            size: Size::new(image.size.w(), image.size.h()).expect("a valid size"),
            binary_alpha: false,
        },
        Some(SceneCursor::Surface(_)) => panic!("a theme image"),
    }
}

/// What one present did.
#[derive(Debug)]
struct Presented {
    wish: PlaneWish,
    /// A frame was queued (and flipped at once).
    queued: bool,
    /// The queued frame had GPU work.
    gpu_work: bool,
    /// Where the queued frame's cursor showed.
    cursor: Option<CursorOutcome>,
    /// How many frames the renderer drew.
    gpu_frames: usize,
    /// The cursor regions those frames drew into the cursor tile.
    drawn_cursors: Vec<Rectangle<i32, Physical>>,
}

/// One output on the fake chain, whose cursor plane takes a cursor of at most [`PLANE`]
/// copied as Smithay copies it, and what the plane policy is told of it besides its render
/// state.
struct Rig {
    state: State,
    renderer: RecordingRenderer,
    frame: OutputFrame,
    capture: Capture,
    cursor_throttled: bool,
}

impl Rig {
    fn new() -> Self {
        Self::with_frame(frame(Transform::Normal))
    }

    fn with_frame(frame: OutputFrame) -> Self {
        let formats = FormatSet::from_iter([Format {
            code: Fourcc::Xrgb8888,
            modifier: Modifier::Linear,
        }]);
        let size = Size::new(W, H).expect("a valid size");
        let state = OutputRenderState::new(output(), frame, FakeOutputScene::new(size), |output| {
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
            chain.copy_cursor_like_smithay(PLANE.into());
            DrmPresenter::new(chain)
        });
        Self {
            state,
            renderer: RecordingRenderer::new(),
            frame,
            capture: Capture::None,
            cursor_throttled: false,
        }
    }

    fn chain(&mut self) -> &mut Chain {
        self.state.presenter_mut().chain_mut()
    }

    /// The plane policy's wish for `scene`'s next frame, as the app asks it (D3 binds it).
    fn wish(&self, scene: &SceneSnapshot) -> PlaneWish {
        let output = OutputFacts {
            encode: EncodeFacts::of(self.state.encode()),
            lut: None,
            depth: Depth::Bits8,
            transform: self.frame.transform(),
            capture: self.capture,
            indicator: false,
            locked: false,
            cursor_plane: Some(Size::new(PLANE.0, PLANE.1).expect("a valid size")),
            cursor_plane_hdr_verified: false,
            cursor_rest: self.state.cursor_rest(),
            cursor_throttled: self.cursor_throttled,
            settings: PlaneSettings {
                direct: true,
                overlay: true,
                rgb10: false,
                hdr10: false,
                cursor_plane: true,
                hdr_cursor_plane: false,
            },
        };
        let frame = FrameFacts {
            framebuffer_effect: false,
            post_pass: false,
            cursor: theme_facts(scene),
            cursor_corrected: false,
            cursor_decoration: false,
            primary_candidate: None,
            overlay_candidates: Vec::new(),
        };
        decide(&output, &frame)
    }

    /// Presents `scene` with the policy's flags.
    fn present(&mut self, scene: &Scene) -> Presented {
        let snapshot = scene.snapshot();
        let wish = self.wish(&snapshot);
        self.present_with(&snapshot, wish)
    }

    /// Presents `snapshot` with `wish`'s flags; a queued frame flips at once.
    fn present_with(&mut self, snapshot: &SceneSnapshot, wish: PlaneWish) -> Presented {
        let recorded = self.renderer.frames().len();
        let outcome = self
            .state
            .present(&mut self.renderer, snapshot, wish.flags)
            .expect("a present");
        let (queued, gpu_work, cursor) = match &outcome {
            FrameOutcome::Queued { frame, planes, .. } => {
                (true, frame.gpu_work.is_some(), Some(planes.cursor))
            }
            FrameOutcome::Skipped | FrameOutcome::Captured { .. } => (false, false, None),
        };
        if queued {
            let flipped = self.state.presenter_mut().flipped().expect("a flip");
            assert!(flipped.is_some(), "the queued frame flipped");
        }
        let frames = &self.renderer.frames()[recorded..];
        let drawn_cursors = frames
            .iter()
            .flat_map(|f| &f.ops)
            .filter_map(|op| match op {
                RecordedOp::BeginCursor { region } => Some(*region),
                _ => None,
            })
            .collect();
        Presented {
            wish,
            queued,
            gpu_work,
            cursor,
            gpu_frames: frames.len(),
            drawn_cursors,
        }
    }

    /// Presents the unchanged `scene` until a present has nothing to show.
    fn settle(&mut self, scene: &Scene) {
        for _ in 0..SETTLE_FRAMES {
            if !self.present(scene).queued {
                return;
            }
        }
        panic!("the output did not settle in {SETTLE_FRAMES} frames");
    }

    /// Where the cursor plane shows the cursor now.
    fn on_plane(&mut self) -> Option<Rectangle<i32, Physical>> {
        self.chain().on_screen_cursor()
    }
}

/// The cursor shows exactly once in the frame `presented` queued: on the plane at `at` and
/// not drawn, or drawn once at `at` and not on the plane.
fn assert_shown_once(rig: &mut Rig, presented: &Presented, at: Rectangle<i32, Physical>) {
    match presented.cursor {
        Some(CursorOutcome::OnPlane) => {
            assert_eq!(rig.on_plane(), Some(at), "on the plane: {presented:?}");
            assert!(
                presented.drawn_cursors.is_empty(),
                "and not drawn: {presented:?}"
            );
        }
        Some(_) => {
            assert_eq!(rig.on_plane(), None, "off the plane: {presented:?}");
            assert_eq!(presented.drawn_cursors, [at], "drawn once: {presented:?}");
        }
        None => panic!("no frame: {presented:?}"),
    }
}

/// Only the DRM presenter's flags offer the cursor; the nested and headless presenters
/// have no planes.
#[test]
fn only_a_commit_that_allows_the_cursor_plane_offers_it() {
    let cursor = PlaneFlags {
        cursor: true,
        ..PlaneFlags::COMPOSITE
    };
    assert!(cursor.offers_cursor_plane());
    assert!(!PlaneFlags::COMPOSITE.offers_cursor_plane());
    let others = PlaneFlags {
        cursor: false,
        ..PlaneFlags {
            primary: true,
            overlay: true,
            cursor: true,
            skip_cursor_only_updates: true,
        }
    };
    assert!(!others.offers_cursor_plane());
    let plan = CommitPlan {
        ack: None,
        viewport_dst: Size::new(W, H).expect("a valid size"),
    };
    assert!(!plan.offers_cursor_plane());
    assert!(!().offers_cursor_plane());
}

/// C2: on the plane, a hundred moves of the cursor alone are a hundred frames, each a
/// commit of the plane without GPU work (P0's frames), the cursor where it moved to.
#[test]
fn a_cursor_on_the_plane_moves_without_gpu_work() {
    let mut rig = Rig::new();
    let mut scene = Scene::new();
    rig.settle(&scene);
    assert_eq!(
        rig.on_plane(),
        Some(scene.cursor_rect()),
        "settled on the plane"
    );
    let queued = rig.chain().queued().len();
    let drawn = rig.renderer.frames().len();

    for step in 0..100 {
        scene.x = 4.0 + f64::from(step % 50);
        let presented = rig.present(&scene);
        assert_eq!(presented.wish.cursor.path, CursorPath::Plane);
        assert!(presented.queued, "a frame for each move");
        assert!(!presented.gpu_work, "no GPU work: {presented:?}");
        assert_eq!(presented.gpu_frames, 0, "nothing drawn: {presented:?}");
        assert_shown_once(&mut rig, &presented, scene.cursor_rect());
    }
    assert_eq!(
        rig.chain().queued().len() - queued,
        100,
        "a hundred commits"
    );
    assert_eq!(rig.renderer.frames().len() - drawn, 0, "no submit");
}

/// C1 (P1, m5a-tables 2.3): wherever the plane fails to take the cursor (its claim, the
/// buffer, the framebuffer, the copy, the TEST), the same frame draws it once, and the
/// outcome says where it failed; the next frame puts it back on the plane.
#[test]
fn a_cursor_the_plane_refuses_is_drawn_by_the_same_frame_wherever_it_fails() {
    for at in [
        NotTakenAt::Claim,
        NotTakenAt::Allocate,
        NotTakenAt::Export,
        NotTakenAt::Copy,
        NotTakenAt::Test,
    ] {
        let mut rig = Rig::new();
        let mut scene = Scene::new();
        rig.settle(&scene);

        rig.chain().refuse_next(PlaneRefusal::Cursor(at));
        scene.x = 20.0;
        let refused = rig.present(&scene);
        assert_eq!(refused.cursor, Some(CursorOutcome::NotTaken(at)), "{at:?}");
        assert!(refused.gpu_work, "{at:?}: drawn by the GPU");
        assert_shown_once(&mut rig, &refused, scene.cursor_rect());

        scene.x = 24.0;
        let back = rig.present(&scene);
        assert_eq!(back.cursor, Some(CursorOutcome::OnPlane), "{at:?}");
        assert_shown_once(&mut rig, &back, scene.cursor_rect());
    }
}

/// m5a-tables 2.1 row 7 (CP-M5a-P): two refusals within ten frames rest the plane; for the
/// next ten frames the cursor is not offered and is composited (the first of them draws it
/// although it did not move: P1's commit), then it is offered again.
#[test]
fn two_refusals_within_ten_frames_rest_the_cursor_plane() {
    let mut rig = Rig::new();
    let mut scene = Scene::new();
    rig.settle(&scene);

    rig.chain()
        .refuse_next(PlaneRefusal::Cursor(NotTakenAt::Test));
    scene.x = 20.0;
    assert_eq!(
        rig.present(&scene).cursor,
        Some(CursorOutcome::NotTaken(NotTakenAt::Test))
    );
    scene.x = 22.0;
    assert_eq!(rig.present(&scene).cursor, Some(CursorOutcome::OnPlane));
    assert_eq!(rig.state.cursor_rest(), None, "one refusal");
    rig.chain()
        .refuse_next(PlaneRefusal::Cursor(NotTakenAt::Copy));
    scene.x = 24.0;
    rig.present(&scene);
    assert_eq!(
        rig.state.cursor_rest(),
        Some(NotTakenAt::Copy),
        "two in ten frames"
    );

    let first = rig.present(&scene);
    assert_eq!(
        first.wish.cursor.reason,
        CursorReason::Resting(NotTakenAt::Copy)
    );
    assert!(!first.wish.flags.cursor);
    assert_eq!(first.cursor, Some(CursorOutcome::NotOffered));
    assert_shown_once(&mut rig, &first, scene.cursor_rect());
    let mut resting = 1;
    while rig.state.cursor_rest().is_some() {
        scene.x += 1.0;
        let presented = rig.present(&scene);
        assert_eq!(presented.cursor, Some(CursorOutcome::NotOffered));
        assert_shown_once(&mut rig, &presented, scene.cursor_rect());
        resting += 1;
        assert!(resting <= 10, "a rest of ten frames");
    }
    assert_eq!(resting, 10);
    scene.x += 1.0;
    let back = rig.present(&scene);
    assert_eq!(back.wish.cursor.path, CursorPath::Plane);
    assert_eq!(back.cursor, Some(CursorOutcome::OnPlane));
    assert_shown_once(&mut rig, &back, scene.cursor_rect());
}

/// m5a-tables 5.3 (3) VT and DPMS × cursor: an output whose CRTC KMS drives anew (the
/// session's activation, a power-on, a wake) tries the cursor plane again from its first
/// frame, also while it rested from it; a frame drawn again for another reason (a render
/// error, a device rebuild) keeps the rest.
#[test]
fn the_crtc_driven_anew_ends_the_rest_from_the_cursor_plane() {
    use crate::output::render_state::InvalidateReason;

    let rest = |rig: &mut Rig, scene: &mut Scene| {
        for at in [NotTakenAt::Test, NotTakenAt::Copy] {
            rig.chain().refuse_next(PlaneRefusal::Cursor(at));
            scene.x += 2.0;
            rig.present(scene);
        }
        assert_eq!(
            rig.state.cursor_rest(),
            Some(NotTakenAt::Copy),
            "the premise"
        );
    };
    for (reason, ends) in [
        (InvalidateReason::SessionResumed, true),
        (InvalidateReason::PowerOn, true),
        (InvalidateReason::Woke, true),
        (InvalidateReason::RenderError, false),
        (InvalidateReason::DeviceRebuilt, false),
    ] {
        let mut rig = Rig::new();
        let mut scene = Scene::new();
        rig.settle(&scene);
        rest(&mut rig, &mut scene);

        rig.state.invalidate_render_state(reason);
        scene.x += 1.0;
        let first = rig.present(&scene);

        let expected = if ends {
            CursorOutcome::OnPlane
        } else {
            CursorOutcome::NotOffered
        };
        assert_eq!(first.cursor, Some(expected), "{reason:?}");
        assert_shown_once(&mut rig, &first, scene.cursor_rect());
    }
}

/// m5a-tables 2.1 rows 4 and 5: an HDR output and a rotated one do not offer the cursor
/// (`HdrOutput`, `Transform`); it is composited, each frame drawing it where it is.
#[test]
fn hdr_and_rotated_outputs_composite_the_cursor() {
    let mut hdr = Rig::new();
    hdr.state
        .set_color(&pq_color(), hdr.state.color_epoch().next());
    let mut rotated = Rig::with_frame(frame(Transform::_90));
    for (rig, reason) in [
        (&mut hdr, CursorReason::HdrOutput),
        (&mut rotated, CursorReason::Transform),
    ] {
        let mut scene = Scene::new();
        for x in [10.0, 12.0] {
            scene.x = x;
            let presented = rig.present(&scene);
            assert_eq!(presented.wish.cursor.reason, reason);
            assert!(!presented.wish.flags.cursor, "{reason:?}");
            assert_eq!(
                presented.cursor,
                Some(CursorOutcome::NotOffered),
                "{reason:?}"
            );
            assert!(
                presented.drawn_cursors.contains(&scene.cursor_rect()),
                "{reason:?}"
            );
            assert_eq!(rig.on_plane(), None, "{reason:?}");
        }
    }
}

/// A capture of the whole output into the compositor's memory that embeds the cursor.
fn embedding_capture() -> CaptureEncode {
    let (ticket, _receipt) = crate::output::capture::capture_ticket();
    CaptureEncode {
        dest: CaptureDest::Host {
            image: CaptureImageKey::new(),
            pixels: HostPixels::new(),
            format: HostFormat::Opaque,
            crop: None,
        },
        damage: Vec::new(),
        cursor: true,
        since: None,
        force: true,
        news_since: None,
        tone: Default::default(),
        ticket,
    }
}

/// C2 (m5a-plan 12 の 7): while a capture that embeds the cursor rides on the output's
/// frames, the cursor is composited (`EmbeddedCapture`): the first frame draws it, though it
/// did not move, so that the capture's encode finds it in the tile; once the capture ends,
/// the cursor is back on the plane, no longer drawn.
#[test]
fn an_embedded_capture_composites_the_cursor_until_it_ends() {
    let mut rig = Rig::new();
    let scene = Scene::new();
    rig.settle(&scene);

    rig.capture = Capture::Embedded;
    let first = rig.present(&scene);
    assert_eq!(first.wish.cursor.reason, CursorReason::EmbeddedCapture);
    assert_eq!(first.cursor, Some(CursorOutcome::NotOffered));
    assert_shown_once(&mut rig, &first, scene.cursor_rect());
    rig.settle(&scene);

    rig.capture = Capture::None;
    let back = rig.present(&scene);
    assert_eq!(back.cursor, Some(CursorOutcome::OnPlane));
    assert_shown_once(&mut rig, &back, scene.cursor_rect());
}

/// The render state's own guard: a frame that carries a capture embedding the cursor does
/// not offer it, whatever its flags (a wish made without the capture's facts); the capture
/// finds the cursor drawn in the tile.
#[test]
fn a_frame_carrying_an_embedding_capture_never_offers_the_cursor() {
    let mut rig = Rig::new();
    let mut scene = Scene::new();
    rig.settle(&scene);

    scene.captures = vec![embedding_capture()];
    let snapshot = scene.snapshot();
    let wish = rig.wish(&snapshot);
    assert!(wish.flags.cursor, "the wish knows of no capture");
    let presented = rig.present_with(&snapshot, wish);
    assert_eq!(presented.cursor, Some(CursorOutcome::NotOffered));
    assert_shown_once(&mut rig, &presented, scene.cursor_rect());
}

/// C2 (m5a-plan 3 の 16, ADR-028 decision 17): a cursor throttled to the content's rate
/// passes SKIP_CURSOR_ONLY_UPDATES to the chain, which then queues no frame for a move of
/// the cursor alone (the plane keeps it where it was); the next frame with new content
/// moves it.
#[test]
fn a_throttled_cursor_moves_with_the_next_content_frame() {
    let mut rig = Rig::new();
    rig.cursor_throttled = true;
    let mut scene = Scene::new();
    rig.settle(&scene);
    let before = scene.cursor_rect();

    scene.x = 30.0;
    let held = rig.present(&scene);
    assert!(held.wish.flags.skip_cursor_only_updates);
    assert!(
        rig.chain()
            .drawn_flags()
            .last()
            .is_some_and(|f| f.skip_cursor_only_updates),
        "the chain was given the flag"
    );
    assert!(!held.queued, "no frame for the cursor alone: {held:?}");
    assert_eq!(rig.on_plane(), Some(before), "the plane keeps it");

    scene.shade = 0.75;
    let content = rig.present(&scene);
    assert!(content.queued && content.gpu_work, "{content:?}");
    assert_shown_once(&mut rig, &content, scene.cursor_rect());
}

/// After a device rebuild the first frame is composited whatever its flags (ADR-028
/// decision 2): the offered cursor is drawn into it, not on the plane, and its outcome does
/// not count towards the rest; the next frame puts it back on the plane.
#[test]
fn the_composited_frame_after_a_device_rebuild_draws_the_cursor() {
    let mut rig = Rig::new();
    let scene = Scene::new();
    rig.settle(&scene);

    rig.state
        .rebuild_device(FakeOutputScene::new(Size::new(W, H).expect("a valid size")));
    let rebuilt = rig.present(&scene);
    assert!(rebuilt.wish.flags.cursor);
    assert_eq!(rebuilt.cursor, Some(CursorOutcome::Composited));
    assert_shown_once(&mut rig, &rebuilt, scene.cursor_rect());
    assert_eq!(rig.state.cursor_rest(), None);
    let back = rig.present(&scene);
    assert_eq!(back.cursor, Some(CursorOutcome::OnPlane));
    assert_shown_once(&mut rig, &back, scene.cursor_rect());
}

/// The cursor plane's copy (no `renderer_pixman`): a theme image larger than the plane is
/// not offered (`TooLarge`, m5a-tables 2.2) and composited; one that fits is copied.
#[test]
fn a_theme_image_larger_than_the_plane_is_composited() {
    let mut rig = Rig::new();
    let large = 40;
    let snapshot = SceneSnapshot {
        cursor: Some(SceneCursor::Image(SceneImage {
            key: OverlayKey(2),
            pixels: vec![200; (large * large * 4) as usize].into(),
            size: Size::new(large, large).expect("a valid size"),
            loc: Point::new(4.0, 4.0),
        })),
        ..SceneSnapshot::default()
    };
    let wish = rig.wish(&snapshot);
    assert_eq!(
        wish.cursor.reason,
        CursorReason::Misfit(crate::output::planes::CursorMisfit::TooLarge)
    );
    let presented = rig.present_with(&snapshot, wish);
    assert_eq!(presented.cursor, Some(CursorOutcome::NotOffered));
    assert_eq!(presented.drawn_cursors, [phys(4, 4, large, large)]);
}

/// `scene` with a small solid away from the cursor, in `shade`: content that changes without
/// damaging the cursor.
fn with_spot(scene: &Scene, shade: f32) -> SceneSnapshot {
    let mut snapshot = scene.snapshot();
    snapshot.overlays.push(SceneOverlay::Solid(SceneSolid {
        key: OverlayKey(3),
        rect: logical(40.0, 30.0, 8.0, 8.0),
        color: Color32F::new(shade, 0.0, 0.0, 1.0),
    }));
    snapshot
}

/// Presents the unchanged `snapshot` with the policy's flags until a present has nothing to
/// show.
fn settle_snapshot(rig: &mut Rig, snapshot: &SceneSnapshot) {
    for _ in 0..SETTLE_FRAMES {
        let wish = rig.wish(snapshot);
        if !rig.present_with(snapshot, wish).queued {
            return;
        }
    }
    panic!("the output did not settle in {SETTLE_FRAMES} frames");
}

/// A cursor composited by the last frame while offered (refused by the plane, or after a
/// device rebuild) that the plane refuses again is drawn again by the refusing frame, though
/// it did not move and nothing under it changed: an offered cursor shows only where its
/// frame draws it, so a frame that left it undrawn would show none. It holds because the
/// buffer the refusing frame draws into is at least two frames old (or new: drawn whole), so
/// its damage holds the last frame's, which drew the cursor; the rest stops a third refusal
/// in a row (review of C12, J-1736).
#[test]
fn a_cursor_refused_again_where_it_was_composited_is_drawn_again() {
    let mut rig = Rig::new();
    let scene = Scene::new();
    settle_snapshot(&mut rig, &with_spot(&scene, 0.25));
    rig.chain()
        .refuse_next(PlaneRefusal::Cursor(NotTakenAt::Test));
    let snapshot = with_spot(&scene, 0.5);
    let wish = rig.wish(&snapshot);
    let first = rig.present_with(&snapshot, wish);
    assert_eq!(
        first.cursor,
        Some(CursorOutcome::NotTaken(NotTakenAt::Test))
    );
    assert_shown_once(&mut rig, &first, scene.cursor_rect());

    rig.chain()
        .refuse_next(PlaneRefusal::Cursor(NotTakenAt::Test));
    let snapshot = with_spot(&scene, 0.75);
    let wish = rig.wish(&snapshot);
    assert!(wish.flags.cursor, "one refusal does not rest the plane");
    let again = rig.present_with(&snapshot, wish);
    assert_eq!(
        again.cursor,
        Some(CursorOutcome::NotTaken(NotTakenAt::Test))
    );
    assert_shown_once(&mut rig, &again, scene.cursor_rect());

    let mut rig = Rig::new();
    settle_snapshot(&mut rig, &with_spot(&scene, 0.25));
    rig.state
        .rebuild_device(FakeOutputScene::new(Size::new(W, H).expect("a valid size")));
    let snapshot = with_spot(&scene, 0.5);
    let wish = rig.wish(&snapshot);
    let rebuilt = rig.present_with(&snapshot, wish);
    assert_eq!(rebuilt.cursor, Some(CursorOutcome::Composited));
    rig.chain()
        .refuse_next(PlaneRefusal::Cursor(NotTakenAt::Test));
    let snapshot = with_spot(&scene, 0.75);
    let wish = rig.wish(&snapshot);
    let refused = rig.present_with(&snapshot, wish);
    assert_eq!(
        refused.cursor,
        Some(CursorOutcome::NotTaken(NotTakenAt::Test))
    );
    assert_shown_once(&mut rig, &refused, scene.cursor_rect());
}
