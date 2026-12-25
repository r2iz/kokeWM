// SPDX-License-Identifier: GPL-3.0-or-later
//! The dmabuf feedback of the surfaces (m5a-plan D4, m5a-tables 3.4): the scanout tranche's
//! formats, the choice of a surface's feedback, and what a client that asked for its
//! surface's receives as an output's frames try, take or refuse it, as it leaves the
//! output's candidacy, as the output goes, as it moves to another output, and as it changes
//! its buffers' format to the one the primary plane's swapchain has.

use std::os::fd::OwnedFd;

use koke_color::OutputColor;
use koke_geom::{OutputFrame, Point, Scale120, Size, Transform};
use koke_resource::census::Census;
use koke_time::Clock as _;
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Format, Fourcc, Modifier};
use smithay::backend::renderer::ImportMem as _;
use smithay::backend::renderer::element::Id;
use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::Rectangle;
use smithay::wayland::compositor::get_children;
use std::rc::Rc;
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    Primaries, TransferFunction,
};

use super::{FeedbackChoice, OutputFeedback, choose, primary_scanout_formats, scanout_formats};
use crate::app::clock::MonotonicClock;
use crate::app::output_planes::{Judged, OutputPlanes, output_facts};
use crate::app::scanout_holds::ScanoutPlane;
use crate::elements::scene::SceneWindowLayer;
use crate::output::drm::{DrmPresenter, ScanoutDepth};
use crate::output::planes::{Candidate, CandidateReason, Capture};
use crate::output::render_state::FrameOutcome;
use crate::output::{
    ElementOutcome, OutputRenderState, PlaneOutcome, PrimaryOutcome, RenderingFallback,
};
use crate::testkit::client::{
    ClientBuffer, ClientSubsurface, ClientToplevel, DmabufCreate, DmabufFeedbackReport, DmabufSpec,
    DmabufSpecPlane, FeedbackTranche, ParamsRequest, TestClient,
};
use crate::testkit::fake_scanout::{FakePlanes, FakeScanout};
use crate::testkit::fake_scene::FakeOutputScene;
use crate::testkit::fixture::Fixture;
use crate::testkit::memfd::MemfdAllocator;
use crate::testkit::recording::RecordingRenderer;
use crate::testkit::tty_journal::{DeviceState, TtyJournal};

const X_TILED: Modifier = Modifier::I915_x_tiled;
const Y_TILED: Modifier = Modifier::I915_y_tiled;

fn format(code: Fourcc, modifier: Modifier) -> Format {
    Format { code, modifier }
}

#[test]
fn nvidia_primary_accepts_other_block_heights_only_for_uncompressed_rgb8() {
    let slot = format(Fourcc::Xrgb8888, Modifier::from(0x0300_0000_0060_6015_u64));
    let other = Modifier::from(0x0300_0000_0060_6013_u64);
    assert!(super::primary_takes(slot, format(Fourcc::Abgr8888, other)));
    assert!(!super::primary_takes(
        slot,
        format(Fourcc::Xrgb2101010, other)
    ));
    assert!(!super::primary_takes(
        slot,
        format(Fourcc::Xrgb8888, Modifier::Linear)
    ));
    assert!(!super::primary_takes(
        slot,
        format(Fourcc::Xrgb8888, Modifier::from(0x0300_0000_0160_6013_u64))
    ));
}

/// What the renderer samples in these tests: XRGB8888 linear and X-tiled, ARGB8888 linear.
fn render() -> FormatSet {
    FormatSet::from_iter([
        format(Fourcc::Xrgb8888, Modifier::Linear),
        format(Fourcc::Xrgb8888, X_TILED),
        format(Fourcc::Argb8888, Modifier::Linear),
    ])
}

/// What a primary plane takes: XRGB8888 linear, X- and Y-tiled, ARGB8888 X-tiled, NV12.
fn plane() -> FormatSet {
    FormatSet::from_iter([
        format(Fourcc::Xrgb8888, Modifier::Linear),
        format(Fourcc::Xrgb8888, X_TILED),
        format(Fourcc::Xrgb8888, Y_TILED),
        format(Fourcc::Argb8888, X_TILED),
        format(Fourcc::Nv12, Modifier::Linear),
    ])
}

/// L0: the scanout tranche is the pairs the plane takes and the renderer samples, by
/// (fourcc, modifier): a fourcc both have with other modifiers is not in it.
#[test]
fn the_scanout_tranche_is_what_the_plane_takes_and_the_renderer_samples() {
    let mut formats: Vec<Format> = scanout_formats(&plane(), &render())
        .iter()
        .copied()
        .collect();
    formats.sort_by_key(|f| (f.code as u32, u64::from(f.modifier)));

    assert_eq!(
        formats,
        [
            format(Fourcc::Xrgb8888, Modifier::Linear),
            format(Fourcc::Xrgb8888, X_TILED),
        ]
    );
    assert_eq!(
        scanout_formats(&FormatSet::default(), &render())
            .iter()
            .count(),
        0
    );
}

#[test]
fn deep_scanout_feedback_matches_the_actual_framebuffer_and_supports_composition() {
    let opaque = format(Fourcc::Xrgb2101010, Modifier::Linear);
    let alpha = format(Fourcc::Argb2101010, Modifier::Linear);
    let tiled = format(Fourcc::Xrgb2101010, X_TILED);
    let implicit = format(Fourcc::Xrgb2101010, Modifier::Invalid);
    let other = format(Fourcc::Xbgr2101010, Modifier::Linear);
    let yuv = format(Fourcc::P010, Modifier::Linear);
    let fp16 = format(Fourcc::Xbgr16161616f, Modifier::Linear);
    let render = FormatSet::from_iter([opaque, alpha, tiled, implicit, yuv, fp16]);
    let plane = FormatSet::from_iter([opaque, implicit, other, yuv, fp16]);
    let feedback = OutputFeedback::new(1, &render, 2, &plane).unwrap();
    assert!(feedback.overlay.is_none());
    assert_eq!(feedback.shared.iter().count(), 2);
    assert!(feedback.shared.contains(&opaque));
    assert!(feedback.shared.contains(&alpha));
    assert_eq!(
        primary_scanout_formats(&feedback.shared, tiled)
            .iter()
            .count(),
        0
    );
}

#[test]
fn the_overlay_tranche_has_only_8_bit_rgb() {
    let ten_bit = format(Fourcc::Xrgb2101010, Modifier::Linear);
    let nv12 = format(Fourcc::Nv12, Modifier::Linear);
    let half_float = format(Fourcc::Xbgr16161616f, Modifier::Linear);
    let with = |set: FormatSet| {
        FormatSet::from_iter(set.iter().copied().chain([ten_bit, nv12, half_float]))
    };

    let shared = scanout_formats(&with(plane()), &with(render()));

    assert!(!shared.contains(&ten_bit), "{shared:?}");
    assert!(!shared.contains(&nv12), "{shared:?}");
    assert!(!shared.contains(&half_float), "{shared:?}");
    assert!(shared.contains(&format(Fourcc::Xrgb8888, Modifier::Linear)));
}

/// cp-m5a-3-review E1-3: a pair of the implicit modifier (`INVALID`) is in no scanout
/// tranche, though the plane and the renderer list it: Smithay makes no framebuffer of a
/// client dmabuf without an explicit modifier (`framebuffer_from_wayland_buffer`, as Weston),
/// so a client that picked it would be composited.
#[test]
fn the_scanout_tranche_has_no_implicit_modifier() {
    let implicit = format(Fourcc::Xrgb8888, Modifier::Invalid);
    let with_implicit =
        |set: FormatSet| FormatSet::from_iter(set.iter().copied().chain([implicit]));

    let shared = scanout_formats(&with_implicit(plane()), &with_implicit(render()));

    assert!(!shared.contains(&implicit), "{shared:?}");
    assert!(shared.contains(&format(Fourcc::Xrgb8888, Modifier::Linear)));
}

/// L0: the primary plane's scanout tranche is the shared pairs (the plane takes them, the
/// renderer samples them) that Smithay's primary plane takes from a client: those whose
/// fourcc, made opaque, and modifier are the swapchain buffers' (`:2993-3007`). A swapchain
/// of an alpha fourcc, or of a pair the renderer does not sample, takes none.
#[test]
fn the_primary_scanout_tranche_is_what_the_swapchain_lets_the_primary_plane_take() {
    let render = FormatSet::from_iter(
        render()
            .iter()
            .copied()
            .chain([format(Fourcc::Argb8888, X_TILED)]),
    );
    let tranche = |swapchain: Format| {
        let shared = scanout_formats(&plane(), &render);
        let mut formats: Vec<Format> = primary_scanout_formats(&shared, swapchain)
            .iter()
            .copied()
            .collect();
        formats.sort_by_key(|f| (f.code as u32, u64::from(f.modifier)));
        formats
    };

    assert_eq!(
        tranche(format(Fourcc::Xrgb8888, X_TILED)),
        [
            format(Fourcc::Argb8888, X_TILED),
            format(Fourcc::Xrgb8888, X_TILED),
        ]
    );
    assert_eq!(
        tranche(format(Fourcc::Xrgb8888, Modifier::Linear)),
        [format(Fourcc::Xrgb8888, Modifier::Linear)]
    );
    assert_eq!(tranche(format(Fourcc::Argb8888, X_TILED)), []);
    assert_eq!(tranche(format(Fourcc::Xrgb8888, Y_TILED)), []);
}

/// L0: m5a-tables 3.4 rows 2–7, in frames that tried the candidate's plane, with whether
/// the candidate's buffer is in another format than the primary plane's swapchain (row 7:
/// Smithay composites it without a reason, and the scanout tranche says which format it
/// would take).
#[test]
fn the_feedback_follows_the_verdict_and_what_the_planes_did() {
    use ElementOutcome::{Rendering, Skipped, ZeroCopy};
    use FeedbackChoice::{Keep, Render, Scanout};
    let tried = Some(Candidate::Try);
    let blocked = Some(Candidate::Not(CandidateReason::PlaneBlocked));
    let (same, other) = (false, true);
    let rows = [
        (tried, Some(Skipped), same, Keep),
        (tried, Some(Skipped), other, Keep),
        (blocked, Some(Skipped), same, Keep),
        (None, Some(Skipped), same, Keep),
        (blocked, Some(Rendering(None)), same, Render),
        (blocked, Some(Rendering(None)), other, Render),
        (
            Some(Candidate::Not(CandidateReason::Effect)),
            Some(ZeroCopy),
            same,
            Render,
        ),
        (None, Some(Rendering(None)), same, Render),
        (None, Some(Rendering(None)), other, Render),
        (tried, Some(ZeroCopy), same, Scanout),
        (
            tried,
            Some(Rendering(Some(RenderingFallback::FormatUnsupported))),
            same,
            Scanout,
        ),
        (
            tried,
            Some(Rendering(Some(RenderingFallback::ScanoutFailed))),
            same,
            Scanout,
        ),
        (tried, Some(Rendering(None)), same, Render),
        (tried, Some(Rendering(None)), other, Scanout),
        (tried, None, same, Render),
        (tried, None, other, Render),
    ];
    for (verdict, shown, other_format, choice) in rows {
        assert_eq!(
            choose(verdict, shown, true, other_format),
            choice,
            "{verdict:?} {shown:?} other format: {other_format}"
        );
    }
}

/// L0: m5a-tables 3.4 row 2a (J-1761): a frame its presenter composited without trying the
/// planes (the first after a device rebuild, one that carries a VRR value) says nothing of
/// the candidate's buffer: it keeps what it has, whatever the frame showed. A refusal of
/// the policy's still brings the render tranche.
#[test]
fn a_frame_that_did_not_try_the_plane_keeps_the_feedback() {
    use ElementOutcome::{Rendering, Skipped};
    use FeedbackChoice::{Keep, Render};
    let tried = Some(Candidate::Try);
    let blocked = Some(Candidate::Not(CandidateReason::PlaneBlocked));
    let rows = [
        (tried, Some(Rendering(None)), Keep),
        (tried, Some(Skipped), Keep),
        (tried, None, Keep),
        (blocked, Some(Rendering(None)), Render),
        (None, Some(Rendering(None)), Render),
    ];
    for (verdict, shown, choice) in rows {
        for other_format in [false, true] {
            assert_eq!(
                choose(verdict, shown, false, other_format),
                choice,
                "{verdict:?} {shown:?} other format: {other_format}"
            );
        }
    }
}

/// An output of `name` at 60 Hz.
fn output(name: &str) -> Output {
    let output = Output::new(
        name.into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "kokeWM".into(),
            model: "test".into(),
            serial_number: String::new(),
        },
    );
    output.change_current_state(
        Some(Mode {
            size: (64, 48).into(),
            refresh: 60_000,
        }),
        None,
        None,
        None,
    );
    output
}

/// The device of the outputs' primary planes (`card0`).
const CARD: (u32, u32) = (226, 0);

/// The format of the primary planes' swapchain buffers in these tests.
const SWAPCHAIN: Format = Format {
    code: Fourcc::Xrgb8888,
    modifier: Modifier::Linear,
};

fn card() -> u64 {
    rustix::fs::makedev(CARD.0, CARD.1)
}

/// A fixture whose dmabuf global advertises what the renderer samples ([`render`] unless
/// given), a client that asked for the dmabuf feedback of its toplevel's surface, and the
/// surface.
struct Rig {
    fixture: Fixture,
    client: TestClient,
    toplevel: ClientToplevel,
    surface: WlSurface,
    sampled: FormatSet,
}

impl Rig {
    fn new() -> Self {
        Self::sampling(render())
    }

    /// As [`Rig::new`], the renderer sampling `sampled`.
    fn sampling(sampled: FormatSet) -> Self {
        let mut rig = Self::unasked_sampling(sampled);
        rig.ask();
        rig
    }

    /// As [`Rig::new`], the client not having asked for the surface's feedback yet.
    fn unasked() -> Self {
        Self::unasked_sampling(render())
    }

    fn unasked_sampling(sampled: FormatSet) -> Self {
        let mut fixture = Fixture::new().expect("a fixture");
        let main_device = fixture.dmabuf_main_device();
        fixture
            .state_mut()
            .advertise_dmabuf(main_device, &sampled)
            .expect("the dmabuf global");
        let mut client = fixture.connect().expect("a client");
        let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let (_, record) = fixture.state().windows().iter().next().expect("one");
        let surface = record
            .window()
            .toplevel()
            .expect("a toplevel")
            .wl_surface()
            .clone();
        Self {
            fixture,
            client,
            toplevel,
            surface,
            sampled,
        }
    }

    /// The client asks for the surface's dmabuf feedback.
    fn ask(&mut self) {
        self.client
            .request_surface_dmabuf_feedback(self.toplevel)
            .expect("the surface's feedback");
        self.fixture
            .roundtrip(&mut self.client)
            .expect("a roundtrip");
    }

    fn feedback(&self) -> OutputFeedback {
        self.feedback_of(&plane())
    }

    /// The feedbacks of an output whose primary plane takes `plane`.
    fn feedback_of(&self, plane: &FormatSet) -> OutputFeedback {
        OutputFeedback::new(
            self.fixture.dmabuf_main_device(),
            &self.sampled,
            card(),
            plane,
        )
        .expect("the feedbacks")
    }

    /// The frame of `output` tried the surface as `verdict` (`None`: no candidate) and
    /// showed it as `shown`, its primary plane's swapchain in [`SWAPCHAIN`]; the client sees
    /// what came of it.
    fn frame(
        &mut self,
        feedback: &mut OutputFeedback,
        output: &Output,
        verdict: Option<Candidate>,
        shown: Option<ElementOutcome>,
    ) {
        self.frame_with(
            feedback,
            output,
            verdict,
            ScanoutPlane::Primary,
            shown,
            Some(SWAPCHAIN),
            true,
        );
    }

    /// [`frame`](Self::frame) with the swapchain in `swapchain` (`None`: no frame was drawn
    /// yet).
    fn frame_on(
        &mut self,
        feedback: &mut OutputFeedback,
        output: &Output,
        verdict: Option<Candidate>,
        shown: Option<ElementOutcome>,
        swapchain: Option<Format>,
    ) {
        self.frame_with(
            feedback,
            output,
            verdict,
            ScanoutPlane::Primary,
            shown,
            swapchain,
            true,
        );
    }

    /// As [`Self::frame`], the frame drawn with the planes allowed if `planes_tried`, else
    /// composited by its presenter (the candidate's plane not tried).
    fn frame_drawn_with(
        &mut self,
        feedback: &mut OutputFeedback,
        output: &Output,
        verdict: Option<Candidate>,
        shown: Option<ElementOutcome>,
        planes_tried: bool,
    ) {
        self.frame_with(
            feedback,
            output,
            verdict,
            ScanoutPlane::Primary,
            shown,
            Some(SWAPCHAIN),
            planes_tried,
        );
    }

    /// As [`Self::frame`], the surface judged for `plane`.
    fn frame_for(
        &mut self,
        feedback: &mut OutputFeedback,
        output: &Output,
        verdict: Option<Candidate>,
        plane: ScanoutPlane,
        shown: Option<ElementOutcome>,
    ) {
        self.frame_with(
            feedback,
            output,
            verdict,
            plane,
            shown,
            Some(SWAPCHAIN),
            true,
        );
    }

    /// The frame of `output` judged the surface for `plane`, its primary plane's swapchain in
    /// `swapchain`, drawn with the planes allowed if `planes_tried`.
    #[expect(
        clippy::too_many_arguments,
        reason = "a test rig's one frame, every input named"
    )]
    fn frame_with(
        &mut self,
        feedback: &mut OutputFeedback,
        output: &Output,
        verdict: Option<Candidate>,
        plane: ScanoutPlane,
        shown: Option<ElementOutcome>,
        swapchain: Option<Format>,
        planes_tried: bool,
    ) {
        let mut planes = PlaneOutcome::default();
        if let Some(shown) = shown {
            planes
                .elements
                .insert(Id::from_wayland_resource(&self.surface), shown);
        }
        let judged: Vec<Judged<'_>> = verdict
            .map(|verdict| Judged {
                surface: &self.surface,
                verdict,
                plane,
                plane_allowed: planes_tried,
            })
            .into_iter()
            .collect();
        feedback.frame(output, &judged, &planes, swapchain);
        self.fixture
            .roundtrip(&mut self.client)
            .expect("a roundtrip");
    }

    fn received(&self) -> (usize, Option<DmabufFeedbackReport>) {
        (
            self.client.surface_dmabuf_feedbacks(self.toplevel),
            self.client.surface_dmabuf_feedback(self.toplevel).cloned(),
        )
    }

    /// The client commits a dmabuf in `format` to the surface.
    fn commit(&mut self, format: Format) {
        let buffer = dmabuf(&mut self.client, format);
        self.client
            .attach_buffer(self.toplevel, buffer)
            .expect("the buffer commit");
        self.fixture
            .roundtrip(&mut self.client)
            .expect("a roundtrip");
        self.fixture
            .settle(&mut [&mut self.client])
            .expect("settled");
    }
}

/// The render tranche of [`render`] on the main device.
fn render_tranche(main_device: u64) -> FeedbackTranche {
    let mut formats: Vec<(u32, u64)> = render()
        .iter()
        .map(|f| (f.code as u32, u64::from(f.modifier)))
        .collect();
    formats.sort();
    FeedbackTranche {
        target_device: main_device,
        scanout: false,
        formats,
    }
}

/// A report's tranches with their formats sorted.
fn sorted(report: &DmabufFeedbackReport) -> Vec<FeedbackTranche> {
    report
        .tranches
        .iter()
        .map(|t| {
            let mut t = t.clone();
            t.formats.sort();
            t
        })
        .collect()
}

/// m5a-tables 3.4 rows 5–7 and "only on change": a candidate a plane took gets the
/// scanout tranche (the output's node, the scanout flag, the shared formats the primary
/// plane takes with its swapchain) before the render tranche; taken again, or refused for its
/// buffer, it gets nothing new; composited without a reason, the render tranche alone; not
/// visible, what it has.
#[test]
fn a_candidate_taken_gets_the_scanout_tranche_first_and_only_changes_are_sent() {
    let mut rig = Rig::new();
    let main_device = rig.fixture.dmabuf_main_device();
    let mut feedback = rig.feedback();
    let output = output("DP-2");
    let (first, initial) = rig.received();
    assert_eq!(first, 1, "the feedback asked for");
    let initial = initial.expect("a feedback");
    assert_eq!(sorted(&initial), [render_tranche(main_device)]);

    let tried = Some(Candidate::Try);
    rig.frame(
        &mut feedback,
        &output,
        tried,
        Some(ElementOutcome::ZeroCopy),
    );
    let (count, report) = rig.received();
    assert_eq!(count, 2);
    let report = report.expect("a feedback");
    assert_eq!(report.main_device, main_device);
    assert_eq!(
        sorted(&report),
        [
            FeedbackTranche {
                target_device: card(),
                scanout: true,
                formats: vec![(Fourcc::Xrgb8888 as u32, u64::from(Modifier::Linear))],
            },
            render_tranche(main_device),
        ]
    );

    rig.frame(
        &mut feedback,
        &output,
        tried,
        Some(ElementOutcome::ZeroCopy),
    );
    rig.frame(
        &mut feedback,
        &output,
        tried,
        Some(ElementOutcome::Rendering(Some(
            RenderingFallback::FormatUnsupported,
        ))),
    );
    rig.frame(&mut feedback, &output, tried, Some(ElementOutcome::Skipped));
    assert_eq!(rig.received().0, 2, "nothing changed");

    rig.frame(
        &mut feedback,
        &output,
        tried,
        Some(ElementOutcome::Rendering(None)),
    );
    let (count, report) = rig.received();
    assert_eq!(count, 3);
    assert_eq!(
        sorted(&report.expect("a feedback")),
        [render_tranche(main_device)]
    );
}

/// Rows 1, 3 and 4: the policy's refusal (a capture: the plane is blocked), the surface
/// leaving the candidacy (no longer fullscreen), and the output going each bring the render
/// tranche back.
#[test]
fn a_refusal_the_end_of_the_candidacy_and_a_gone_output_bring_the_render_tranche_back() {
    for case in ["refused", "no candidate", "gone"] {
        let mut rig = Rig::new();
        let main_device = rig.fixture.dmabuf_main_device();
        let mut feedback = rig.feedback();
        let output = output("DP-2");
        rig.frame(
            &mut feedback,
            &output,
            Some(Candidate::Try),
            Some(ElementOutcome::ZeroCopy),
        );
        assert_eq!(rig.received().0, 2, "{case}: the scanout tranche");

        match case {
            "refused" => rig.frame(
                &mut feedback,
                &output,
                Some(Candidate::Not(CandidateReason::PlaneBlocked)),
                Some(ElementOutcome::Rendering(None)),
            ),
            "no candidate" => rig.frame(&mut feedback, &output, None, None),
            _ => {
                feedback.output_gone(&output);
                rig.fixture.roundtrip(&mut rig.client).expect("a roundtrip");
            }
        }

        let (count, report) = rig.received();
        assert_eq!(count, 3, "{case}");
        assert_eq!(
            sorted(&report.expect("a feedback")),
            [render_tranche(main_device)],
            "{case}"
        );
    }
}

/// The output moves (the window goes fullscreen on another output): while both show it, the
/// first stays its primary output and the other sends nothing; when the first lets it go,
/// the other, which drew it first, gives it its own scanout tranche at once
/// (cp-m5a-2-review B2-4), and its next frame sends nothing new.
#[test]
fn a_surface_moving_to_another_output_gets_that_outputs_scanout_tranche() {
    let mut rig = Rig::new();
    let main_device = rig.fixture.dmabuf_main_device();
    let mut left = rig.feedback();
    let card1 = rustix::fs::makedev(226, 1);
    let mut right =
        OutputFeedback::new(main_device, &render(), card1, &plane()).expect("the feedbacks");
    let (dp2, hdmi) = (output("DP-2"), output("HDMI-A-2"));
    let tried = Some(Candidate::Try);
    rig.frame(&mut left, &dp2, tried, Some(ElementOutcome::ZeroCopy));
    assert_eq!(rig.received().0, 2);

    rig.frame(&mut right, &hdmi, tried, Some(ElementOutcome::ZeroCopy));
    assert_eq!(rig.received().0, 2, "DP-2 is still its primary output");
    rig.frame(&mut left, &dp2, None, None);
    let (count, report) = rig.received();
    assert_eq!(count, 3, "DP-2 let it go to HDMI-A-2");
    let report = report.expect("a feedback");
    assert_eq!(report.tranches[0].target_device, card1);
    assert!(report.tranches[0].scanout);
    rig.frame(&mut right, &hdmi, tried, Some(ElementOutcome::ZeroCopy));

    assert_eq!(rig.received().0, 3, "nothing new");
    rig.frame(&mut right, &hdmi, None, None);
    let (count, report) = rig.received();
    assert_eq!(count, 4, "HDMI-A-2 let it go");
    assert_eq!(
        sorted(&report.expect("a feedback")),
        [render_tranche(main_device)]
    );
}

/// B2-4: what the other output offered is what the surface gets when the first lets it go:
/// the render tranche when that output's plane policy refused it, and when it showed it
/// nowhere.
#[test]
fn a_surface_let_go_gets_what_the_other_output_offered() {
    for (case, verdict, shown) in [
        (
            "refused",
            Some(Candidate::Not(CandidateReason::PlaneBlocked)),
            Some(ElementOutcome::Rendering(None)),
        ),
        ("not shown", Some(Candidate::Try), None),
    ] {
        let mut rig = Rig::new();
        let main_device = rig.fixture.dmabuf_main_device();
        let mut left = rig.feedback();
        let card1 = rustix::fs::makedev(226, 1);
        let mut right =
            OutputFeedback::new(main_device, &render(), card1, &plane()).expect("the feedbacks");
        let (dp2, hdmi) = (output("DP-2"), output("HDMI-A-2"));
        rig.frame(
            &mut left,
            &dp2,
            Some(Candidate::Try),
            Some(ElementOutcome::ZeroCopy),
        );
        rig.frame(&mut right, &hdmi, verdict, shown);
        rig.frame(&mut left, &dp2, None, None);

        let (count, report) = rig.received();
        assert_eq!(count, 3, "{case}");
        assert_eq!(
            sorted(&report.expect("a feedback")),
            [render_tranche(main_device)],
            "{case}"
        );
    }
}

/// cp-m5a-2-review B2-6: a client that asks for its surface's feedback only after an output
/// chose one (a still fullscreen window) gets that one, not the global's default; nothing
/// new follows while the choice holds.
#[test]
fn a_surface_asking_for_its_feedback_late_gets_the_one_chosen() {
    let mut rig = Rig::unasked();
    let mut feedback = rig.feedback();
    let dp2 = output("DP-2");
    let tried = Some(Candidate::Try);
    rig.frame(&mut feedback, &dp2, tried, Some(ElementOutcome::ZeroCopy));
    assert_eq!(rig.received().0, 0, "not asked yet");

    rig.ask();

    let (count, report) = rig.received();
    assert_eq!(count, 1);
    let report = report.expect("a feedback");
    assert_eq!(report.tranches[0].target_device, card());
    assert!(report.tranches[0].scanout, "the scanout tranche first");
    rig.frame(&mut feedback, &dp2, tried, Some(ElementOutcome::ZeroCopy));
    assert_eq!(rig.received().0, 1, "nothing new");
}

/// CP-M5b-4 K3-1 (ADR-028 decision 11, m5a-tables 3.4 row 3): a candidate the primary
/// plane took that its output still judges but no longer shows under its own id (its window
/// drawn as its raw layer, D-2: the policy says `Layer`) loses its eligibility: the render
/// tranche, sent once, to the feedback it has and to one asked for after; while another
/// output is its primary scan-out output, this one sends nothing; and one that offered it
/// its scanout tranche hands it that one (B2-4).
#[test]
fn a_candidate_no_longer_shown_under_its_id_gets_the_render_tranche() {
    let in_layer = Some(Candidate::Not(CandidateReason::Layer));
    let tried = Some(Candidate::Try);
    let taken = Some(ElementOutcome::ZeroCopy);
    let card1 = rustix::fs::makedev(226, 1);
    for case in ["its output", "another output's", "handed"] {
        let mut rig = Rig::new();
        let main_device = rig.fixture.dmabuf_main_device();
        let mut left = rig.feedback();
        let mut right =
            OutputFeedback::new(main_device, &render(), card1, &plane()).expect("the feedbacks");
        let (dp2, hdmi) = (output("DP-2"), output("HDMI-A-2"));
        rig.frame(&mut left, &dp2, tried, taken);
        assert_eq!(rig.received().0, 2, "{case}: the scanout tranche");

        match case {
            "its output" => {
                rig.frame(&mut left, &dp2, in_layer, None);
                let (count, report) = rig.received();
                assert_eq!(count, 3, "{case}");
                assert_eq!(
                    sorted(&report.expect("a feedback")),
                    [render_tranche(main_device)],
                    "{case}"
                );
                rig.frame(&mut left, &dp2, in_layer, None);
                assert_eq!(rig.received().0, 3, "{case}: nothing new");
                rig.ask();
                let (count, report) = rig.received();
                assert_eq!(count, 4, "{case}: the one asked for late");
                assert_eq!(
                    sorted(&report.expect("a feedback")),
                    [render_tranche(main_device)],
                    "{case}: asked for late"
                );
            }
            "another output's" => {
                rig.frame(&mut right, &hdmi, in_layer, None);
                assert_eq!(rig.received().0, 2, "{case}: DP-2 is its primary output");
            }
            _ => {
                rig.frame(&mut right, &hdmi, tried, taken);
                rig.frame(&mut left, &dp2, in_layer, None);
                let (count, report) = rig.received();
                assert_eq!(count, 3, "{case}");
                let report = report.expect("a feedback");
                assert_eq!(report.tranches[0].target_device, card1, "{case}");
                assert!(report.tranches[0].scanout, "{case}");
            }
        }
    }
}

/// An output whose primary plane takes nothing the renderer samples has no scanout tranche:
/// a candidate taken keeps the render tranche (nothing sent).
#[test]
fn without_shared_formats_there_is_no_scanout_tranche() {
    let mut rig = Rig::new();
    let mut feedback = OutputFeedback::new(
        rig.fixture.dmabuf_main_device(),
        &render(),
        card(),
        &FormatSet::from_iter([format(Fourcc::Nv12, Modifier::Linear)]),
    )
    .expect("the feedbacks");

    rig.frame(
        &mut feedback,
        &output("DP-2"),
        Some(Candidate::Try),
        Some(ElementOutcome::ZeroCopy),
    );

    assert_eq!(rig.received().0, 1, "the render tranche it had");
}

/// The scanout tranche follows the swapchain's format: a new format (another modifier after
/// a depth change and back) gives the candidate taken the tranche of the new one, and before
/// any frame was drawn (no format known) the candidate keeps the render tranche.
#[test]
fn the_scanout_tranche_follows_the_swapchains_format() {
    let mut rig = Rig::new();
    let main_device = rig.fixture.dmabuf_main_device();
    let mut feedback = rig.feedback();
    let output = output("DP-2");
    let tried = Some(Candidate::Try);
    let taken = Some(ElementOutcome::ZeroCopy);

    rig.frame_on(&mut feedback, &output, tried, taken, None);
    assert_eq!(
        rig.received().0,
        1,
        "no swapchain format: the render tranche it had"
    );

    rig.frame_on(
        &mut feedback,
        &output,
        tried,
        taken,
        Some(format(Fourcc::Xrgb8888, X_TILED)),
    );
    let (count, report) = rig.received();
    assert_eq!(count, 2);
    assert_eq!(
        sorted(&report.expect("a feedback")),
        [
            FeedbackTranche {
                target_device: card(),
                scanout: true,
                formats: vec![(Fourcc::Xrgb8888 as u32, u64::from(X_TILED))],
            },
            render_tranche(main_device),
        ]
    );

    rig.frame(&mut feedback, &output, tried, taken);
    let (count, report) = rig.received();
    assert_eq!(count, 3);
    assert_eq!(
        sorted(&report.expect("a feedback"))[0].formats,
        [(Fourcc::Xrgb8888 as u32, u64::from(Modifier::Linear))]
    );
}

/// L2 (m5a-plan 4.5, s9-feedback; CP-M5a-2 B2-3): a fullscreen client whose first dmabuf has
/// another modifier than the primary plane's swapchain is composited without a reason
/// (Smithay's primary plane takes only the swapchain's format), and gets the scanout tranche
/// of the swapchain's pair; once it commits a buffer of that pair, the primary plane takes
/// it and the client gets nothing more: no round trip through the render tranche.
#[test]
fn a_client_in_another_format_gets_the_swapchains_pair_and_is_scanned_out_once_it_changes() {
    let mut rig = ScanoutRig::new(format(Fourcc::Xrgb8888, X_TILED));
    let main_device = rig.fixture.dmabuf_main_device();
    assert_eq!(rig.received().0, 1, "the feedback asked for");

    let first = rig.frame();
    assert_eq!(first.primary, PrimaryOutcome::Composited);
    assert_eq!(
        first.elements.get(&rig.root()),
        Some(&ElementOutcome::Rendering(None))
    );
    let (count, report) = rig.received();
    assert_eq!(count, 2, "the scanout tranche");
    assert_eq!(
        sorted(&report.expect("a feedback")),
        [
            FeedbackTranche {
                target_device: card(),
                scanout: true,
                formats: vec![(Fourcc::Xrgb8888 as u32, u64::from(Modifier::Linear))],
            },
            render_tranche(main_device),
        ]
    );

    rig.commit(format(Fourcc::Xrgb8888, Modifier::Linear));
    for _ in 0..3 {
        let planes = rig.frame();
        assert!(
            matches!(planes.primary, PrimaryOutcome::Scanout(_)),
            "{planes:?}"
        );
        assert_eq!(
            planes.elements.get(&rig.root()),
            Some(&ElementOutcome::ZeroCopy)
        );
        rig.commit(format(Fourcc::Xrgb8888, Modifier::Linear));
    }
    assert_eq!(
        rig.received().0,
        2,
        "no round trip through the render tranche"
    );
}

/// A fixture whose dmabuf global advertises [`render`], a client's fullscreen window of a
/// 64x48 dmabuf whose surface's feedback the client asked for, and an output of the
/// buffer's size presenting on a fake chain (its swapchain in [`SWAPCHAIN`], its primary
/// plane taking client buffers), with its planes and its feedback.
struct ScanoutRig {
    fixture: Fixture,
    client: TestClient,
    toplevel: ClientToplevel,
    render: OutputRenderState<FakeOutputScene, DrmPresenter<FakeScanout<MemfdAllocator>>>,
    renderer: RecordingRenderer,
    frame: OutputFrame,
    planes: OutputPlanes,
    feedback: OutputFeedback,
    /// The scene carries its window's raw layer, as `WindowLayers::attach` gives it on the
    /// GPU to a window of several surfaces under the curve (D-2).
    layered: bool,
    layer: Id,
    _census: Census,
}

impl ScanoutRig {
    /// The rig, the client's first buffer in `first`.
    fn new(first: Format) -> Self {
        let mut fixture = Fixture::new().expect("a fixture");
        let main_device = fixture.dmabuf_main_device();
        fixture
            .state_mut()
            .advertise_dmabuf(main_device, &render())
            .expect("the dmabuf global");
        let mut client = fixture.connect().expect("a client");
        let toplevel = client.create_toplevel().expect("a toplevel");
        client.set_fullscreen(toplevel).expect("fullscreen");
        client
            .request_surface_dmabuf_feedback(toplevel)
            .expect("the surface's feedback");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let buffer = dmabuf(&mut client, first);
        client
            .ack_configure_and_attach_buffer(toplevel, buffer)
            .expect("the buffer commit");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        fixture.settle(&mut [&mut client]).expect("settled");
        let frame = OutputFrame::new(
            Point::new(0, 0),
            Size::new(64, 48).expect("a size"),
            Scale120::ONE,
            Transform::Normal,
        )
        .expect("an output frame");
        let state = OutputRenderState::new(
            output("DP-2"),
            frame,
            FakeOutputScene::new(Size::new(64, 48).expect("a size")),
            |output| {
                let mut chain = FakeScanout::new(
                    output,
                    MemfdAllocator::new(),
                    FormatSet::from_iter([SWAPCHAIN, format(Fourcc::Xrgb8888, X_TILED)]),
                    TtyJournal::new(),
                    DeviceState::new(),
                );
                chain.set_planes(FakePlanes {
                    primary: true,
                    overlays: 0,
                    cursor: false,
                });
                DrmPresenter::new(chain)
            },
        );
        let census = Census::default();
        let feedback =
            OutputFeedback::new(main_device, &render(), card(), &plane()).expect("the feedbacks");
        Self {
            fixture,
            client,
            toplevel,
            render: state,
            renderer: RecordingRenderer::new(),
            frame,
            planes: OutputPlanes::new(&census),
            feedback,
            layered: false,
            layer: Id::new(),
            _census: census,
        }
    }

    /// The client commits a new dmabuf in `format`.
    fn commit(&mut self, format: Format) {
        let buffer = dmabuf(&mut self.client, format);
        self.client
            .attach_buffer(self.toplevel, buffer)
            .expect("the buffer commit");
        self.fixture
            .roundtrip(&mut self.client)
            .expect("a roundtrip");
        self.fixture
            .settle(&mut [&mut self.client])
            .expect("settled");
    }

    /// Presents a frame of the scene (no cursor) as the TTY's heads do: the plane policy's
    /// wish, the present, the planes' hold, the feedback (with the chain's swapchain
    /// format), and the flip; the client sees what came of it. Returns what the planes took.
    fn frame(&mut self) -> PlaneOutcome {
        let id = self.fixture.output_id();
        let mut scene = self.fixture.state_mut().scene_at(id, MonotonicClock.now());
        scene.cursor = None;
        if self.layered {
            let texture = self
                .renderer
                .import_memory(&[0; 64 * 48 * 4], Fourcc::Argb8888, (64, 48).into(), false)
                .expect("an import");
            scene.windows[0].layer = Some(SceneWindowLayer {
                id: self.layer.clone(),
                texture: Rc::new(texture),
                rect: Rectangle::from_size((64, 48).into()),
                scale: Scale120::ONE,
                revision: 1,
            });
        }
        let facts = output_facts(
            &OutputColor::Sdr.encode_plan(),
            ScanoutDepth::Bits8,
            Transform::Normal,
            Capture::None,
            false,
            None,
            None,
        );
        let flags = self.planes.wish(
            &facts,
            &OutputColor::Sdr,
            &mut scene,
            &self.frame,
            MonotonicClock.now(),
        );
        let FrameOutcome::Queued { frame, planes, .. } = self
            .render
            .present(&mut self.renderer, &scene, flags)
            .expect("presented")
        else {
            panic!("a frame");
        };
        if self.planes.queued(frame.id, &planes) {
            self.render
                .invalidate_render_state(crate::output::InvalidateReason::PlanePath);
        }
        let swapchain = self.render.presenter_mut().swapchain_format();
        self.feedback.frame(
            self.render.output(),
            &self.planes.judged(&planes),
            &planes,
            swapchain,
        );
        self.render
            .presenter_mut()
            .flipped()
            .expect("no error")
            .expect("the flip");
        self.planes.flipped(frame.id);
        self.fixture
            .roundtrip(&mut self.client)
            .expect("a roundtrip");
        planes
    }

    fn received(&self) -> (usize, Option<DmabufFeedbackReport>) {
        (
            self.client.surface_dmabuf_feedbacks(self.toplevel),
            self.client.surface_dmabuf_feedback(self.toplevel).cloned(),
        )
    }

    /// The client commits a new dmabuf in `format` to `subsurface`.
    fn commit_to(&mut self, subsurface: ClientSubsurface, format: Format) {
        let buffer = dmabuf(&mut self.client, format);
        self.client
            .attach_subsurface_buffer(subsurface, buffer)
            .expect("the buffer commit");
        self.fixture
            .roundtrip(&mut self.client)
            .expect("a roundtrip");
        self.fixture
            .settle(&mut [&mut self.client])
            .expect("settled");
    }

    /// The window's one subsurface.
    fn child(&self) -> WlSurface {
        let (_, record) = self.fixture.state().windows().iter().next().expect("one");
        let root = record
            .window()
            .toplevel()
            .expect("a toplevel")
            .wl_surface()
            .clone();
        let mut children = get_children(&root);
        assert_eq!(children.len(), 1, "one subsurface");
        children.remove(0)
    }

    fn root(&self) -> Id {
        let (_, record) = self.fixture.state().windows().iter().next().expect("one");
        Id::from_wayland_resource(record.window().toplevel().expect("a toplevel").wl_surface())
    }
}

/// L2 (CP-M5b-4 K3-1; ADR-028 decision 11, CP-M5b-0's D-2): a fullscreen window's
/// subsurface of a dmabuf over all of the output, which the primary plane takes, gets the
/// scanout tranche; once it is PQ, its window of two surfaces is drawn as its raw layer
/// curved to SDR (no element of the subsurface's own: the policy says `Layer`; present gives
/// it the layer's outcome, K1-1), and the subsurface gets the render tranche alone, once, on
/// the feedback it has and on one its client asks for after.
#[test]
fn a_subsurface_drawn_in_its_windows_raw_layer_gets_the_render_tranche() {
    let mut rig = ScanoutRig::new(SWAPCHAIN);
    let main_device = rig.fixture.dmabuf_main_device();
    let video = rig
        .client
        .create_subsurface(rig.toplevel, (0, 0))
        .expect("a subsurface");
    rig.client
        .commit(rig.toplevel)
        .expect("the parent's commit");
    rig.client
        .request_surface_dmabuf_feedback(video)
        .expect("the subsurface's feedback");
    rig.commit_to(video, SWAPCHAIN);
    let video_surface = rig.child();
    let video_id = Id::from_wayland_resource(&video_surface);
    assert_eq!(rig.client.surface_dmabuf_feedbacks(video), 1);

    let planes = rig.frame();
    assert!(
        matches!(planes.primary, PrimaryOutcome::Scanout(_)),
        "{planes:?}"
    );
    assert_eq!(
        planes.elements.get(&video_id),
        Some(&ElementOutcome::ZeroCopy)
    );
    let report = rig
        .client
        .surface_dmabuf_feedback(video)
        .expect("a feedback");
    assert_eq!(rig.client.surface_dmabuf_feedbacks(video), 2);
    assert!(report.tranches[0].scanout, "the scanout tranche first");

    let manager = rig.client.bind_color_manager(2).expect("a manager");
    let creator = rig.client.create_params(manager).expect("a creator");
    for request in [
        ParamsRequest::TfNamed(TransferFunction::St2084Pq.into()),
        ParamsRequest::PrimariesNamed(Primaries::Bt2020.into()),
    ] {
        rig.client.params(creator, request).expect("a request");
    }
    let pq = rig.client.create_from_params(creator).expect("a create");
    rig.fixture.roundtrip(&mut rig.client).expect("a roundtrip");
    let color = rig
        .client
        .get_color_surface(manager, video)
        .expect("a color object");
    rig.client
        .set_surface_description(color, pq, 0)
        .expect("a set");
    rig.commit_to(video, SWAPCHAIN);
    rig.layered = true;

    for n in 0..3 {
        let planes = rig.frame();
        assert_eq!(planes.primary, PrimaryOutcome::Composited, "{n}");
        assert_eq!(
            planes.elements.get(&video_id),
            Some(&ElementOutcome::Rendering(None)),
            "{n}: in the layer, with the layer's outcome"
        );
        let judged = rig.planes.judged(&planes);
        assert!(
            judged.iter().any(|j| j.surface == &video_surface
                && j.verdict == Candidate::Not(CandidateReason::Layer)),
            "{n}: still judged, in the layer"
        );
    }
    let (count, report) = (
        rig.client.surface_dmabuf_feedbacks(video),
        rig.client.surface_dmabuf_feedback(video).cloned(),
    );
    assert_eq!(count, 3, "the render tranche, once");
    assert_eq!(
        sorted(&report.expect("a feedback")),
        [render_tranche(main_device)]
    );

    rig.client
        .request_surface_dmabuf_feedback(video)
        .expect("the subsurface's feedback again");
    rig.fixture.roundtrip(&mut rig.client).expect("a roundtrip");
    assert_eq!(rig.client.surface_dmabuf_feedbacks(video), 4);
    assert_eq!(
        sorted(
            rig.client
                .surface_dmabuf_feedback(video)
                .expect("a feedback")
        ),
        [render_tranche(main_device)],
        "asked for after the change"
    );
}

/// A 64x48 dmabuf of `client` in `format`, its plane a pipe whose implicit fence has
/// signaled (the fixture's import check takes any fd).
fn dmabuf(client: &mut TestClient, format: Format) -> ClientBuffer {
    let (read, write): (OwnedFd, OwnedFd) = rustix::pipe::pipe().expect("a pipe");
    rustix::io::write(&write, b"x").expect("the fence signals");
    client
        .create_dmabuf_with(
            DmabufSpec {
                width: 64,
                height: 48,
                fourcc: format.code as u32,
                modifier: u64::from(format.modifier),
                planes: vec![DmabufSpecPlane {
                    fd: read,
                    offset: 0,
                    stride: 64 * 4,
                }],
            },
            DmabufCreate::Immediate,
        )
        .expect("a dmabuf")
}

/// J-1761: a frame its presenter composited without trying the planes (after a device
/// rebuild, or carrying a VRR value) shows the candidate `Rendering(None)`; the surface keeps
/// its scanout tranche, so the next frame that scans it out again sends nothing: no round
/// trip through the render tranche.
#[test]
fn a_frame_its_presenter_composited_keeps_the_scanout_tranche() {
    let mut rig = Rig::new();
    let mut feedback = rig.feedback();
    let output = output("DP-2");
    let tried = Some(Candidate::Try);
    rig.frame(
        &mut feedback,
        &output,
        tried,
        Some(ElementOutcome::ZeroCopy),
    );
    let (scanout, report) = rig.received();
    assert_eq!(scanout, 2, "the scanout tranche");
    let report = report.expect("a feedback");

    rig.frame_drawn_with(
        &mut feedback,
        &output,
        tried,
        Some(ElementOutcome::Rendering(None)),
        false,
    );
    rig.frame(
        &mut feedback,
        &output,
        tried,
        Some(ElementOutcome::ZeroCopy),
    );

    let (count, kept) = rig.received();
    assert_eq!(count, scanout, "nothing sent");
    assert_eq!(kept, Some(report));
}

/// An overlay candidate (D5; J-1904) gets the scanout tranche of the pairs the primary plane
/// takes and the renderer samples, whatever the primary plane's swapchain; and a refusal of
/// it without a reason says nothing of its format (row 6a is the primary plane's, whose
/// swapchain is the only format it takes): the render tranche. The same buffer refused
/// without a reason as the primary candidate gets the swapchain's pair.
#[test]
fn an_overlay_candidate_gets_the_shared_pairs_and_row_6a_is_the_primary_planes() {
    let mut rig = Rig::new();
    let main_device = rig.fixture.dmabuf_main_device();
    rig.commit(format(Fourcc::Xrgb8888, X_TILED));
    let mut feedback = rig.feedback();
    let output = output("DP-2");
    let tried = Some(Candidate::Try);
    let scanout = |formats: Vec<(u32, u64)>| {
        vec![
            FeedbackTranche {
                target_device: card(),
                scanout: true,
                formats,
            },
            render_tranche(main_device),
        ]
    };
    let xr24 = |modifier: Modifier| (Fourcc::Xrgb8888 as u32, u64::from(modifier));

    rig.frame_for(
        &mut feedback,
        &output,
        tried,
        ScanoutPlane::Overlay,
        Some(ElementOutcome::ZeroCopy),
    );
    let (count, report) = rig.received();
    assert_eq!(count, 2, "the overlay's scanout tranche");
    assert_eq!(
        sorted(&report.expect("a feedback")),
        scanout(vec![xr24(Modifier::Linear), xr24(X_TILED)])
    );

    rig.frame_for(
        &mut feedback,
        &output,
        tried,
        ScanoutPlane::Overlay,
        Some(ElementOutcome::Rendering(None)),
    );
    let (count, report) = rig.received();
    assert_eq!(count, 3);
    assert_eq!(
        sorted(&report.expect("a feedback")),
        [render_tranche(main_device)],
        "an overlay's refusal without a reason: the render tranche"
    );

    rig.frame_for(
        &mut feedback,
        &output,
        tried,
        ScanoutPlane::Primary,
        Some(ElementOutcome::Rendering(None)),
    );
    let (count, report) = rig.received();
    assert_eq!(count, 4);
    assert_eq!(
        sorted(&report.expect("a feedback")),
        scanout(vec![xr24(Modifier::Linear)]),
        "the primary plane's refusal of another format: the swapchain's pair (row 6a)"
    );
}

/// The formats a renderer samples whose device samples XRGB8888 LINEAR, NV12 of LINEAR,
/// X_TILED, 4_TILED and RC_CCS, and P010 of LINEAR and 4_TILED, and whose start-up check
/// supports NV12 of LINEAR, 4_TILED and RC_CCS and P010 of 4_TILED, read NV12 of X_TILED
/// back wrong and did not finish P010 of LINEAR (W4: what `VkRenderer` advertises).
fn sampled_after_the_check() -> FormatSet {
    use crate::drm_modifiers::{I915_4_TILED, I915_4_TILED_DG2_RC_CCS};
    use crate::vk_smithay::ModifierPolicy;
    use crate::vk_smithay::formats::RendererFormats;
    use koke_gpu::CheckOutcome;

    let device = [
        (format(Fourcc::Xrgb8888, Modifier::Linear), 1),
        (format(Fourcc::Nv12, Modifier::Linear), 2),
        (format(Fourcc::Nv12, X_TILED), 2),
        (format(Fourcc::Nv12, I915_4_TILED), 2),
        (format(Fourcc::Nv12, I915_4_TILED_DG2_RC_CCS), 2),
        (format(Fourcc::P010, Modifier::Linear), 2),
        (format(Fourcc::P010, I915_4_TILED), 2),
    ];
    let checks = [
        (
            format(Fourcc::Nv12, Modifier::Linear),
            CheckOutcome::Supported,
        ),
        (format(Fourcc::Nv12, X_TILED), CheckOutcome::InvalidResult),
        (format(Fourcc::Nv12, I915_4_TILED), CheckOutcome::Supported),
        (
            format(Fourcc::Nv12, I915_4_TILED_DG2_RC_CCS),
            CheckOutcome::Supported,
        ),
        (
            format(Fourcc::P010, Modifier::Linear),
            CheckOutcome::Timeout,
        ),
        (format(Fourcc::P010, I915_4_TILED), CheckOutcome::Supported),
    ];
    RendererFormats::of_device(&device, &checks, ModifierPolicy::CcsCc).sample
}

/// W4 (CP-M5b-1 (d), J-2534, ADR-029 decisions 27 and 30), L2: the YUV pairs of LINEAR,
/// X_TILED and 4_TILED whose start-up check passed are in the render tranche of the
/// global's default feedback and of a surface's, and in no scanout tranche though the
/// primary plane takes them (they are always composited); a pair whose check did not pass
/// (read back wrong, unchecked) and one of another modifier (RC_CCS) are in neither.
#[test]
fn the_render_tranche_offers_the_checked_yuv_pairs_and_no_scanout_tranche_does() {
    use crate::drm_modifiers::{I915_4_TILED, I915_4_TILED_DG2_RC_CCS};

    let sampled = sampled_after_the_check();
    let mut rig = Rig::sampling(sampled.clone());
    let main_device = rig.fixture.dmabuf_main_device();
    let pair = |code: Fourcc, modifier: Modifier| (code as u32, u64::from(modifier));
    let render = FeedbackTranche {
        target_device: main_device,
        scanout: false,
        formats: {
            let mut formats = vec![
                pair(Fourcc::Xrgb8888, Modifier::Linear),
                pair(Fourcc::Nv12, Modifier::Linear),
                pair(Fourcc::Nv12, I915_4_TILED),
                pair(Fourcc::P010, I915_4_TILED),
            ];
            formats.sort();
            formats
        },
    };

    rig.client.request_dmabuf_feedback().expect("asked");
    rig.fixture.roundtrip(&mut rig.client).expect("a roundtrip");
    let default = rig.client.dmabuf_feedback().expect("the default feedback");
    assert_eq!(default.main_device, main_device);
    assert_eq!(sorted(default), std::slice::from_ref(&render));

    let every_pair = [
        format(Fourcc::Xrgb8888, Modifier::Linear),
        format(Fourcc::Nv12, Modifier::Linear),
        format(Fourcc::Nv12, X_TILED),
        format(Fourcc::Nv12, I915_4_TILED),
        format(Fourcc::Nv12, I915_4_TILED_DG2_RC_CCS),
        format(Fourcc::P010, Modifier::Linear),
        format(Fourcc::P010, I915_4_TILED),
    ];
    let mut feedback = rig.feedback_of(&FormatSet::from_iter(every_pair));
    rig.frame(
        &mut feedback,
        &output("DP-2"),
        Some(Candidate::Try),
        Some(ElementOutcome::ZeroCopy),
    );
    let (count, report) = rig.received();
    assert_eq!(count, 2);
    assert_eq!(
        sorted(&report.expect("a feedback")),
        [
            FeedbackTranche {
                target_device: card(),
                scanout: true,
                formats: vec![pair(Fourcc::Xrgb8888, Modifier::Linear)],
            },
            render,
        ]
    );
}
