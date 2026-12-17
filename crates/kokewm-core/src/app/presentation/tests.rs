// SPDX-License-Identifier: GPL-3.0-or-later
//! The presentation feedback against the headless fixture (m2-plan F2): a submitted frame
//! presents the feedback of the surfaces its output paces when it shows, with its time,
//! refresh, sequence and flags, in order; a frame that is dropped, or a redraw that changes
//! nothing, discards it.

use std::time::Duration;

use koke_geom::{Point, Rect};
use koke_time::{Clock, MonoTime};
use smithay::reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::Kind;

use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Format, Fourcc, Modifier};
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::Kind as ElementKind;
use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};
use smithay::utils::Rectangle;

use super::{FrameId, Redraw, Shown};
use crate::app::clock::MonotonicClock;
use crate::app::policy::bridge::Effect;
use crate::input::OutputId;
use crate::output::drm::DrmPresenter;
use crate::output::{OutputPresenter as _, PlaneFlags, PresentOutcome, PresentedFrame};
use crate::testkit::client::{
    ClientFeedback, ClientToplevel, FeedbackEvent, PresentedFeedback, ShmContents, TestClient,
};
use crate::testkit::fake_scanout::{FakePlanes, FakeScanout};
use crate::testkit::fixture::Fixture;
use crate::testkit::memfd::MemfdAllocator;
use crate::testkit::recording::RecordingRenderer;
use crate::testkit::scanout_elements::PlaneElement;
use crate::testkit::tty_journal::{DeviceState, TtyJournal};
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// A frame of a 60 Hz output.
const FRAME_60: Duration = Duration::from_nanos(16_666_667);

fn now() -> MonoTime {
    MonotonicClock.now()
}

fn after(t: MonoTime, d: Duration) -> MonoTime {
    t.checked_add(d).expect("a time")
}

/// The fixture's only window.
fn only_window(fixture: &Fixture) -> WindowId {
    let windows = fixture.state().windows();
    assert_eq!(windows.len(), 1, "one window");
    windows.iter().map(|(id, _)| id).next().expect("one window")
}

/// Asks for the feedback of a new buffer's commit on `toplevel`, and lets the compositor
/// apply it.
fn commit_with_feedback(
    fixture: &mut Fixture,
    client: &mut TestClient,
    toplevel: ClientToplevel,
) -> ClientFeedback {
    let feedback = client
        .request_presentation_feedback(toplevel)
        .expect("a feedback");
    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a buffer commit");
    fixture.roundtrip(client).expect("a roundtrip");
    feedback
}

/// Output `id` redraws as `redraw`, and the client sees what that told it.
fn redraw(fixture: &mut Fixture, client: &mut TestClient, id: OutputId, redraw: Redraw) {
    fixture.state_mut().output_redrawn(id, redraw);
    fixture.roundtrip(client).expect("a roundtrip");
}

/// Frame `frame` of output `id` shows as `shown`, and the client sees what that told it.
fn show(fixture: &mut Fixture, client: &mut TestClient, id: OutputId, frame: u64, shown: Shown) {
    fixture.state_mut().frame_shown(id, FrameId(frame), shown);
    fixture.roundtrip(client).expect("a roundtrip");
}

/// What a 60 Hz output's vblank at `t`, the `seq`th, tells a feedback (on `output`).
fn presented_at(t: MonoTime, seq: u64, output: &str) -> FeedbackEvent {
    FeedbackEvent::Presented(PresentedFeedback {
        time: t.since_origin(),
        refresh: FRAME_60,
        seq,
        flags: (Kind::Vsync | Kind::HwClock | Kind::HwCompletion).bits(),
        outputs: vec![output.into()],
    })
}

/// The feedback of a commit is presented when the frame its output's redraw submitted
/// flips, with the vblank's time, the output's refresh and the vblank's sequence, the
/// output synced first; not before. The clock is CLOCK_MONOTONIC's.
#[test]
fn a_frame_presents_its_surfaces_feedback_when_it_shows() {
    let mut fixture = Fixture::new().expect("a fixture");
    let id = fixture.output_id();
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    assert_eq!(client.presentation_clock(), Some(MonotonicClock::ID));
    assert_eq!(MonotonicClock::ID, 1, "CLOCK_MONOTONIC");

    let feedback = commit_with_feedback(&mut fixture, &mut client, toplevel);
    redraw(&mut fixture, &mut client, id, Redraw::Submitted(FrameId(7)));
    assert_eq!(client.feedback_event(feedback), None, "not before the flip");

    let t = now();
    show(
        &mut fixture,
        &mut client,
        id,
        7,
        Shown::vblank(t, FRAME_60, 1_000, true),
    );
    assert_eq!(
        client.feedback_event(feedback),
        Some(&presented_at(t, 1_000, "fixture-1"))
    );
}

/// m5a-plan 4.13 (L2): a frame of an output running at a variable refresh (VRR applied)
/// tells the shortest interval between its frames to a client of wp_presentation version 2,
/// and a zero refresh to one of version 1, which knows no variable refresh (Smithay's rule
/// for the versions); its time, sequence and flags are the vblank's either way.
#[test]
fn under_vrr_version_2_is_told_the_shortest_interval_and_version_1_zero() {
    let shortest = Duration::from_nanos(6_944_444);
    let mut fixture = Fixture::new().expect("a fixture");
    let id = fixture.output_id();
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let (t1, t2) = (now(), after(now(), shortest));

    let v1 = commit_with_feedback(&mut fixture, &mut client, toplevel);
    redraw(&mut fixture, &mut client, id, Redraw::Submitted(FrameId(1)));
    client.bind_presentation(2).expect("version 2");
    let v2 = commit_with_feedback(&mut fixture, &mut client, toplevel);
    redraw(&mut fixture, &mut client, id, Redraw::Submitted(FrameId(2)));
    for (frame, t, seq) in [(1, t1, 10), (2, t2, 11)] {
        show(
            &mut fixture,
            &mut client,
            id,
            frame,
            Shown::vblank(t, FRAME_60, seq, true).at_variable_refresh(shortest),
        );
    }

    let told = |refresh, t: MonoTime, seq| {
        FeedbackEvent::Presented(PresentedFeedback {
            time: t.since_origin(),
            refresh,
            seq,
            flags: (Kind::Vsync | Kind::HwClock | Kind::HwCompletion).bits(),
            outputs: vec!["fixture-1".into()],
        })
    };
    assert_eq!(
        client.feedback_event(v1),
        Some(&told(Duration::ZERO, t1, 10))
    );
    assert_eq!(client.feedback_event(v2), Some(&told(shortest, t2, 11)));
}

/// Successive frames present their feedback in order, each with its own time and
/// sequence; an update superseded before a redraw took it is discarded first.
#[test]
fn feedback_is_told_in_order_with_each_frames_time() {
    let mut fixture = Fixture::new().expect("a fixture");
    let id = fixture.output_id();
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let t1 = now();
    let t2 = after(t1, FRAME_60);

    let first = commit_with_feedback(&mut fixture, &mut client, toplevel);
    redraw(&mut fixture, &mut client, id, Redraw::Submitted(FrameId(1)));
    // Committed while the first frame's flip is pending.
    let superseded = commit_with_feedback(&mut fixture, &mut client, toplevel);
    let second = commit_with_feedback(&mut fixture, &mut client, toplevel);
    show(
        &mut fixture,
        &mut client,
        id,
        1,
        Shown::vblank(t1, FRAME_60, 100, true),
    );
    redraw(&mut fixture, &mut client, id, Redraw::Submitted(FrameId(2)));
    show(
        &mut fixture,
        &mut client,
        id,
        2,
        Shown::vblank(t2, FRAME_60, 101, true),
    );

    assert_eq!(client.feedback_order(), [superseded, first, second]);
    assert_eq!(
        client.feedback_event(superseded),
        Some(&FeedbackEvent::Discarded)
    );
    assert_eq!(
        client.feedback_event(first),
        Some(&presented_at(t1, 100, "fixture-1"))
    );
    assert_eq!(
        client.feedback_event(second),
        Some(&presented_at(t2, 101, "fixture-1"))
    );
}

/// A frame that is dropped instead of showing (its output turned off, or its flip
/// abandoned) discards its feedback; a late word that it showed changes nothing.
#[test]
fn a_dropped_frame_discards_its_feedback() {
    let mut fixture = Fixture::new().expect("a fixture");
    let id = fixture.output_id();
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let feedback = commit_with_feedback(&mut fixture, &mut client, toplevel);
    redraw(&mut fixture, &mut client, id, Redraw::Submitted(FrameId(3)));

    fixture.state_mut().frames_dropped(id);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.feedback_event(feedback),
        Some(&FeedbackEvent::Discarded)
    );

    show(
        &mut fixture,
        &mut client,
        id,
        3,
        Shown::vblank(now(), FRAME_60, 5, true),
    );
    assert_eq!(client.feedback_order(), [feedback], "told once");
}

/// A frame the backend says never showed (the host discarded it) discards its feedback,
/// and that of its output's older frames; a newer frame's stays.
#[test]
fn a_discarded_frame_discards_its_feedback_and_the_older_ones() {
    let mut fixture = Fixture::new().expect("a fixture");
    let id = fixture.output_id();
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let older = commit_with_feedback(&mut fixture, &mut client, toplevel);
    redraw(
        &mut fixture,
        &mut client,
        id,
        Redraw::Submitted(FrameId(10)),
    );
    let discarded = commit_with_feedback(&mut fixture, &mut client, toplevel);
    redraw(
        &mut fixture,
        &mut client,
        id,
        Redraw::Submitted(FrameId(11)),
    );
    let newer = commit_with_feedback(&mut fixture, &mut client, toplevel);
    redraw(
        &mut fixture,
        &mut client,
        id,
        Redraw::Submitted(FrameId(12)),
    );

    fixture.state_mut().frame_discarded(id, FrameId(11));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.feedback_order(), [older, discarded]);
    assert_eq!(
        client.feedback_event(older),
        Some(&FeedbackEvent::Discarded)
    );

    let t = now();
    show(&mut fixture, &mut client, id, 12, Shown::committed(t));
    assert_eq!(
        client.feedback_event(newer),
        Some(&FeedbackEvent::Presented(PresentedFeedback {
            time: t.since_origin(),
            refresh: Duration::ZERO,
            seq: 0,
            flags: 0,
            outputs: vec!["fixture-1".into()],
        })),
        "a host that does not tell: the commit's time, no flags"
    );
}

/// Frames 1, 2 and 3 of output `id`, each with a new commit's feedback, or none for frame 2
/// unless `feedback_on_2`.
fn three_frames(
    fixture: &mut Fixture,
    client: &mut TestClient,
    id: OutputId,
    feedback_on_2: bool,
) -> [Option<ClientFeedback>; 3] {
    let toplevel = fixture.map_toplevel(client).expect("a mapped toplevel");
    let mut feedback = [None; 3];
    for (n, told) in (1..).zip(&mut feedback) {
        if n != 2 || feedback_on_2 {
            *told = Some(commit_with_feedback(fixture, client, toplevel));
        }
        redraw(fixture, client, id, Redraw::Submitted(FrameId(n)));
    }
    feedback
}

/// A frame the host says never showed, told before the older frames (it superseded them
/// before the host sampled it, m5a CP-M5a-P P2-1), discards only its own feedback: an older
/// frame told later presents its feedback, and a newer one's stays. With no feedback of
/// its own, nothing is told.
#[test]
fn a_frame_discarded_out_of_order_leaves_the_other_frames() {
    for feedback_on_2 in [true, false] {
        let mut fixture = Fixture::new().expect("a fixture");
        let id = fixture.output_id();
        let mut client = fixture.connect().expect("a client");
        let [first, second, third] = three_frames(&mut fixture, &mut client, id, feedback_on_2);
        let [first, third] = [first, third].map(|f| f.expect("a feedback"));

        fixture.state_mut().frame_discarded_one(id, FrameId(2));
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let discarded: Vec<_> = second.into_iter().collect();
        assert_eq!(client.feedback_order(), discarded, "only frame 2's");
        if let Some(second) = second {
            assert_eq!(
                client.feedback_event(second),
                Some(&FeedbackEvent::Discarded)
            );
        }

        let t = now();
        fixture
            .state_mut()
            .frame_shown_one(id, FrameId(1), Shown::vblank(t, FRAME_60, 40, true));
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(
            client.feedback_event(first),
            Some(&presented_at(t, 40, "fixture-1")),
            "frame 1 still showed (feedback on frame 2: {feedback_on_2})"
        );
        assert_eq!(client.feedback_event(third), None, "frame 3 still waits");

        let t3 = after(t, FRAME_60);
        fixture
            .state_mut()
            .frame_shown_one(id, FrameId(3), Shown::vblank(t3, FRAME_60, 41, true));
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(
            client.feedback_event(third),
            Some(&presented_at(t3, 41, "fixture-1"))
        );
    }
}

/// A newer frame shown before an older one (another of the host's outputs presented it
/// first, m5a CP-M5a-P P2-1) presents only its own feedback: the older frame presents its
/// own when it shows.
#[test]
fn a_frame_shown_out_of_order_leaves_the_older_frames() {
    let mut fixture = Fixture::new().expect("a fixture");
    let id = fixture.output_id();
    let mut client = fixture.connect().expect("a client");
    let feedback = three_frames(&mut fixture, &mut client, id, true);
    let [first, second, third] = feedback.map(|f| f.expect("a feedback"));
    let t = now();

    fixture
        .state_mut()
        .frame_shown_one(id, FrameId(2), Shown::vblank(t, FRAME_60, 50, true));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.feedback_order(), [second], "only frame 2's");
    assert_eq!(
        client.feedback_event(second),
        Some(&presented_at(t, 50, "fixture-1"))
    );

    let t1 = after(t, FRAME_60);
    fixture
        .state_mut()
        .frame_shown_one(id, FrameId(1), Shown::vblank(t1, FRAME_60, 51, true));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.feedback_event(first),
        Some(&presented_at(t1, 51, "fixture-1"))
    );
    assert_eq!(client.feedback_event(third), None, "frame 3 still waits");
}

/// A redraw that changes nothing (the surface hidden behind others) discards the feedback
/// of the surfaces its output paces: their updates did not show.
#[test]
fn an_unchanged_redraw_discards_the_feedback() {
    let mut fixture = Fixture::new().expect("a fixture");
    let id = fixture.output_id();
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let feedback = commit_with_feedback(&mut fixture, &mut client, toplevel);

    redraw(&mut fixture, &mut client, id, Redraw::Unchanged);
    assert_eq!(
        client.feedback_event(feedback),
        Some(&FeedbackEvent::Discarded)
    );
}

/// A surface on two outputs goes with the frames of its primary output only.
#[test]
fn the_feedback_goes_with_the_primary_outputs_frame() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel_with(
            &mut client,
            ShmContents::SizedPattern {
                width: 1400,
                height: 48,
            },
            |_, _| Ok(()),
        )
        .expect("a mapped toplevel");
    let feedback = commit_with_feedback(&mut fixture, &mut client, toplevel);

    redraw(&mut fixture, &mut client, right, Redraw::Unchanged);
    redraw(
        &mut fixture,
        &mut client,
        right,
        Redraw::Submitted(FrameId(1)),
    );
    show(
        &mut fixture,
        &mut client,
        right,
        1,
        Shown::vblank(now(), FRAME_60, 1, true),
    );
    assert_eq!(
        client.feedback_event(feedback),
        None,
        "not the right output's"
    );

    redraw(
        &mut fixture,
        &mut client,
        left,
        Redraw::Submitted(FrameId(1)),
    );
    let t = now();
    show(
        &mut fixture,
        &mut client,
        left,
        1,
        Shown::vblank(t, FRAME_60, 9, false),
    );
    let Some(FeedbackEvent::Presented(presented)) = client.feedback_event(feedback) else {
        panic!("presented by the left output");
    };
    assert_eq!(presented.outputs, ["fixture-1"]);
    assert_eq!(presented.seq, 9);
    assert_eq!(
        presented.flags,
        (Kind::Vsync | Kind::HwCompletion).bits(),
        "a time that is not the hardware's"
    );
}

/// What no output shows (a minimized window) has its feedback discarded by the fallback.
#[test]
fn the_fallback_discards_the_feedback_of_what_no_output_shows() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let window = only_window(&fixture);
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMinimized(window, true)));
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let feedback = commit_with_feedback(&mut fixture, &mut client, toplevel);
    if client.feedback_event(feedback).is_none() {
        let deadline = fixture
            .state()
            .frame_callbacks_deadline()
            .expect("the fallback waits");
        fixture.state_mut().frame_callbacks_due(deadline);
        fixture.roundtrip(&mut client).expect("a roundtrip");
    }
    assert_eq!(
        client.feedback_event(feedback),
        Some(&FeedbackEvent::Discarded)
    );
}

/// An output that goes drops its frames in flight: their feedback is discarded.
#[test]
fn an_output_that_goes_discards_the_feedback_of_its_frames() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let [_, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let window = only_window(&fixture);
    let size = fixture.state().windows().world().windows[0].rect.size();
    let rect = Rect::new(Point::new(1300.0, 100.0), size).expect("a rect");
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(window, rect)));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let feedback = commit_with_feedback(&mut fixture, &mut client, toplevel);
    redraw(
        &mut fixture,
        &mut client,
        right,
        Redraw::Submitted(FrameId(4)),
    );

    fixture.remove_output(right);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.feedback_event(feedback),
        Some(&FeedbackEvent::Discarded)
    );
}

/// A DRM presenter on the fake chain of a 64x48 output with a cursor plane, its renderer,
/// and a cursor that wants the plane.
struct PlanesOnly {
    presenter: DrmPresenter<FakeScanout<MemfdAllocator>>,
    renderer: RecordingRenderer,
    cursor: PlaneElement,
    /// The chain follows it while it lives.
    _output: Output,
}

/// The cursor plane, as the frames want it.
const CURSOR_PLANE: PlaneFlags = PlaneFlags {
    cursor: true,
    ..PlaneFlags::COMPOSITE
};

impl PlanesOnly {
    /// The presenter after the frames the GPU drew settled, the cursor on its plane: from
    /// then on [`queue`](Self::queue)'s frames change the cursor's plane only. The id of the
    /// last frame queued.
    fn new() -> (Self, u64) {
        let output = Output::new(
            "p0-presentation".into(),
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
        let formats = FormatSet::from_iter([Format {
            code: Fourcc::Xrgb8888,
            modifier: Modifier::Linear,
        }]);
        let mut chain = FakeScanout::new(
            &output,
            MemfdAllocator::new(),
            formats,
            TtyJournal::new(),
            DeviceState::new(),
        );
        chain.set_planes(FakePlanes {
            cursor: true,
            ..FakePlanes::default()
        });
        let mut this = Self {
            presenter: DrmPresenter::new(chain),
            renderer: RecordingRenderer::new(),
            cursor: PlaneElement::new(
                ElementKind::Cursor,
                Rectangle::new((4, 4).into(), (8, 8).into()),
                Color32F::new(1.0, 1.0, 1.0, 1.0),
            ),
            _output: output,
        };
        let mut last = None;
        while let Some(frame) = this.present().frame() {
            assert!(frame.gpu_work.is_some(), "{frame:?}");
            this.presenter
                .flipped()
                .expect("no error")
                .expect("the flip");
            last = Some(frame.id.0);
            assert!(frame.id.0 < 8, "the output does not settle");
        }
        (this, last.expect("a frame the GPU drew"))
    }

    fn present(&mut self) -> PresentOutcome {
        self.presenter
            .present(
                &mut self.renderer,
                std::slice::from_ref(&self.cursor),
                CURSOR_PLANE,
            )
            .expect("presented")
    }

    /// The cursor moves on its plane, and the frame is queued.
    fn queue(&mut self) -> PresentedFrame {
        let dx = if self.cursor.geometry.loc.x > 40 {
            -40
        } else {
            1
        };
        self.cursor.move_by(dx, 0);
        match self.present() {
            PresentOutcome::Queued(frame, _) => frame,
            PresentOutcome::Skipped => panic!("not queued"),
        }
    }
}

/// P0 (m5a-plan 4.10): a hundred frames the GPU does no work for (a cursor moving on its
/// plane), numbered by a real DRM presenter on the fake chain: each carries the feedback its
/// redraw took, by its id, and presents it at its flip; the frame callbacks are answered at
/// each flip; and a fifo barrier clears at the frame after the redraw that latched it.
#[test]
fn frames_without_gpu_work_present_answer_and_clear_fifo_barriers_by_their_ids() {
    let mut fixture = Fixture::new().expect("a fixture");
    let id = fixture.output_id();
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    client.create_fifo(toplevel).expect("a fifo");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (mut planes, warm) = PlanesOnly::new();
    let started = planes.renderer.frames().len();
    let done_before = client.frames_done(toplevel);
    let mut t = now();
    let mut ids = Vec::new();

    for n in 1..=100 {
        client.request_frame(toplevel).expect("a frame callback");
        let feedback = commit_with_feedback(&mut fixture, &mut client, toplevel);
        let frame = planes.queue();
        assert_eq!(frame.gpu_work, None, "frame {n}");
        redraw(&mut fixture, &mut client, id, Redraw::Submitted(frame.id));
        assert_eq!(client.feedback_event(feedback), None, "frame {n}: not yet");
        let flipped = planes
            .presenter
            .flipped()
            .expect("no error")
            .expect("the flip");
        assert_eq!(flipped.frame, frame);
        t = after(t, FRAME_60);
        show(
            &mut fixture,
            &mut client,
            id,
            frame.id.0,
            Shown::vblank(t, FRAME_60, n, true),
        );
        fixture
            .state_mut()
            .send_frame_callbacks(id, t, Some(FRAME_60));
        fixture.roundtrip(&mut client).expect("a roundtrip");

        assert_eq!(
            client.feedback_event(feedback),
            Some(&presented_at(t, n, "fixture-1")),
            "frame {n}"
        );
        assert_eq!(
            client.frames_done(toplevel),
            done_before + n as usize,
            "frame {n}"
        );
        ids.push(frame.id.0);
    }
    assert_eq!(
        ids,
        (warm + 1..=warm + 100).collect::<Vec<u64>>(),
        "one id per frame"
    );
    assert_eq!(
        planes.renderer.frames().len(),
        started,
        "the GPU did no work"
    );

    let set = client.shm_buffer(toplevel).expect("a buffer");
    client.fifo(toplevel, true, false).expect("fifo requests");
    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a buffer commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let waits = client.shm_buffer(toplevel).expect("a buffer");
    client.fifo(toplevel, true, true).expect("fifo requests");
    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a buffer commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(client.is_released(set), "the barrier's commit applied");
    assert!(!client.is_released(waits), "held by the barrier");

    let frame = planes.queue();
    assert!(
        fixture
            .state_mut()
            .output_redrawn(id, Redraw::Submitted(frame.id)),
        "the redraw of a frame without GPU work latches the barrier"
    );
    planes
        .presenter
        .flipped()
        .expect("no error")
        .expect("the flip");
    t = after(t, FRAME_60);
    fixture
        .state_mut()
        .frame_shown(id, frame.id, Shown::vblank(t, FRAME_60, 101, true));
    fixture
        .state_mut()
        .send_frame_callbacks(id, t, Some(FRAME_60));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(
        client.is_released(waits),
        "the barrier cleared at the frame after its redraw"
    );
}

/// ADR-028 decision 13 (m5a-plan 3 の 32): `ZERO_COPY` is per surface, not per frame: the
/// feedback of a surface whose element the frame's planes scanned out carries it, the other
/// surfaces' of the same frame do not, and a later frame that composites the surface does
/// not either.
#[test]
fn zero_copy_marks_only_the_surfaces_the_planes_scanned_out() {
    let mut fixture = Fixture::new().expect("a fixture");
    let id = fixture.output_id();
    let mut client = fixture.connect().expect("a client");
    let scanned = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let composited = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let scanned_id = {
        let windows = fixture.state().windows();
        let mut surfaces = windows.iter().map(|(_, record)| {
            record
                .window()
                .toplevel()
                .expect("a toplevel")
                .wl_surface()
                .clone()
        });
        let first = surfaces.next().expect("the first toplevel");
        smithay::backend::renderer::element::Id::from_wayland_resource(&first)
    };
    let t = after(now(), FRAME_60);

    let on_plane = commit_with_feedback(&mut fixture, &mut client, scanned);
    let rendered = commit_with_feedback(&mut fixture, &mut client, composited);
    redraw(&mut fixture, &mut client, id, Redraw::Submitted(FrameId(1)));
    fixture
        .state_mut()
        .frame_scanned_out(id, FrameId(1), [&scanned_id]);
    show(
        &mut fixture,
        &mut client,
        id,
        1,
        Shown::vblank(t, FRAME_60, 1, true),
    );

    let flags = |client: &TestClient, feedback| match client.feedback_event(feedback) {
        Some(FeedbackEvent::Presented(presented)) => presented.flags,
        other => panic!("not presented: {other:?}"),
    };
    assert_eq!(
        flags(&client, on_plane),
        (Kind::Vsync | Kind::HwClock | Kind::HwCompletion | Kind::ZeroCopy).bits()
    );
    assert_eq!(
        flags(&client, rendered),
        (Kind::Vsync | Kind::HwClock | Kind::HwCompletion).bits()
    );

    let later = commit_with_feedback(&mut fixture, &mut client, scanned);
    redraw(&mut fixture, &mut client, id, Redraw::Submitted(FrameId(2)));
    show(
        &mut fixture,
        &mut client,
        id,
        2,
        Shown::vblank(after(t, FRAME_60), FRAME_60, 2, true),
    );
    assert_eq!(
        flags(&client, later),
        (Kind::Vsync | Kind::HwClock | Kind::HwCompletion).bits(),
        "composited in the later frame"
    );
}

#[test]
fn only_accepted_immediate_flips_omit_vsync_and_refresh() {
    let mut fixture = Fixture::new().unwrap();
    let id = fixture.output_id();
    let mut client = fixture.connect().unwrap();
    let top = fixture.map_toplevel(&mut client).unwrap();
    client.bind_presentation(2).unwrap();
    let base = now();
    for (seq, accepted) in [(1, false), (2, true), (3, true), (4, false)] {
        let feedback = commit_with_feedback(&mut fixture, &mut client, top);
        redraw(
            &mut fixture,
            &mut client,
            id,
            Redraw::Submitted(FrameId(seq)),
        );
        let received = after(base, FRAME_60 * seq as u32);
        // Two async flips can carry the same vblank stamp, older than the first presentation.
        let stamp = if accepted {
            base
        } else {
            after(base, FRAME_60 * seq as u32 - FRAME_60 / 2)
        };
        let shown = Shown::vblank(stamp, FRAME_60, seq, true)
            .at_variable_refresh(FRAME_60)
            .with_async_flip(accepted, received);
        show(&mut fixture, &mut client, id, seq, shown);
        let Some(FeedbackEvent::Presented(event)) = client.feedback_event(feedback) else {
            panic!("missing feedback")
        };
        assert_eq!(
            event.refresh,
            if accepted { Duration::ZERO } else { FRAME_60 }
        );
        assert_eq!(
            event.time,
            if accepted { received } else { stamp }.since_origin()
        );
        let mut flags = Kind::HwCompletion;
        flags.set(Kind::HwClock, !accepted);
        flags.set(Kind::Vsync, !accepted);
        assert_eq!(event.flags, flags.bits());
    }
}
