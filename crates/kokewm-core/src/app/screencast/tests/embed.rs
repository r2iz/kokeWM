// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (judgment-log 140): `[capture] policy_cursor = "embed"` on fake streams and the fake
//! capture drawer. An output's cast whose consumer draws the cursor (cursor mode "metadata")
//! draws the policy's cursor into each frame whose scene shows it, as a cast that embeds the
//! cursor does, and tells the transparent image on each of them; the first frames without it
//! tell the plain cursor's image again. A switch draws each buffer whole once; a reload
//! switches a running cast at its next frame; the lock and a hidden cursor give way; the
//! output's cursor stays off its plane while the cast embeds; both end lines count the frames
//! and the switches. Under the default `theme` nothing of this happens; the other casts and a
//! window's never embed.

use std::time::Duration;

use koke_dbus::Reply;
use koke_dbus::mutter::{CastId, CastSource, CursorMode};
use koke_pipewire::{CursorMeta, VideoFormat};
use koke_policy::contract::{DeclareImage, Point as PolicyPoint};
use koke_render::EncodeDamage;

use super::{
    FORMAT, Told, consume, draw_offscreens, fake_cursor, mapped, monitor, placed, published_window,
    request_with, size, start_of, told,
};
use crate::app::cursor::declared::{CursorDeclaration, CursorForm, CursorId, CursorScope};
use crate::app::cursor::look::Look;
use crate::app::policy::images::ImageKey;
use crate::config::PolicyCursorCapture;
use crate::output::planes::Capture as PlaneCapture;
use crate::testkit::fake_capture::FakeCaptureDrawer;
use crate::testkit::fake_cast_stream::{FakeCastStreams, FakeStream, QueuedFrame};
use crate::testkit::fake_cursor::FakeCursorTheme;
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::BTN_LEFT;
use crate::testkit::log_capture::capture;
use crate::wm::interactive::Interaction;

/// The first output of `Fixture::two_outputs`: 1920 × 1200 at 1.5.
const SCALED: VideoFormat = VideoFormat {
    width: 1920,
    height: 1200,
    ..FORMAT
};

/// The transparent image told: one pixel, four bytes.
const TRANSPARENT: Option<(u32, u32, usize)> = Some((1, 1, 4));
/// The plain cursor's image at 1.5: the fake theme's 24 px image is 36 pixels.
const PLAIN: Option<(u32, u32, usize)> = Some((36, 36, 36 * 36 * 4));
/// The plain image's hotspot at 1.5 (the fake theme's at (size / 4, size / 3)).
const HOTSPOT: (i32, i32) = (9, 12);

/// Two outputs, the fake theme of 24 px, the pointer at (100, 50) on the first, and the
/// captures' policy cursor `value`.
fn fixture_with(value: PolicyCursorCapture) -> Fixture {
    let mut fixture = Fixture::two_outputs().unwrap();
    fake_cursor(&mut fixture, 24);
    fixture.pointer_at(100.0, 50.0);
    policy_cursor(&mut fixture, value);
    fixture
}

/// The configuration's `[capture] policy_cursor` is `value` from now on, as a reload makes
/// it.
fn policy_cursor(fixture: &mut Fixture, value: PolicyCursorCapture) {
    let mut config = fixture.state().config().clone();
    config.capture.policy_cursor = value;
    fixture.state_mut().use_config(config);
}

/// The policy declares its cursor 1 everywhere, of `form`: a 16 × 16 opaque image at scale 1,
/// its hotspot at (8, 8).
fn declare(fixture: &mut Fixture, form: CursorForm) {
    let rgba = [255, 0, 0, 255].repeat(16 * 16);
    let image = DeclareImage {
        key: ImageKey::of(16, 16, 120, &rgba).as_bytes().to_vec(),
        width: 16,
        height: 16,
        scale120: 120,
        rgba,
    };
    let key = ImageKey::from_wire(&image.key).expect("a key");
    fixture.state_mut().restore_policy_images([image]);
    fixture
        .state_mut()
        .declare_policy_cursor(CursorDeclaration {
            id: CursorId(1),
            look: Look::Image(key),
            hotspot: PolicyPoint { x: 8.0, y: 8.0 },
            scope: CursorScope::Everywhere,
            form,
            brightness: 1.0,
            live: None,
        })
        .expect("declared");
}

/// The policy forgets its cursor.
fn forget(fixture: &mut Fixture) {
    fixture.state_mut().forget_policy_cursor(CursorId(1));
}

/// The metadata cast 7 of the first output, placed and negotiated with four memfds.
fn metadata_cast(fixture: &mut Fixture) -> FakeStream {
    let (_streams, stream, reply) = start_of(fixture, monitor("fixture-1"), CursorMode::Metadata);
    placed(fixture, &stream, reply, SCALED, 4);
    stream
}

/// What an output frame asked of a capture: whether it reads the cursor tile, whether it is
/// drawn from what its buffer shows (else whole), and whether it is decided from what the
/// stream's last frame showed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Asked {
    cursor: bool,
    since: bool,
    news_since: bool,
}

/// The drawers of an output's frames and of the casts' offscreens (the cursor's image).
struct Drawers {
    output: FakeCaptureDrawer,
    images: FakeCaptureDrawer,
}

impl Drawers {
    fn new() -> Self {
        Self {
            output: FakeCaptureDrawer::new(),
            images: FakeCaptureDrawer::new(),
        }
    }
}

/// One iteration of the first output: its frame (which changed the scene if `changed`)
/// drawn by `drawers.output`, the offscreens (the cursor's image) drawn by `drawers.images`,
/// both completed, then the iteration's end; the captures the frame asked for. The frames
/// queued wait in the streams; the next paced deadline passes.
fn iteration(fixture: &mut Fixture, drawers: &mut Drawers, changed: bool) -> Vec<Asked> {
    let id = fixture.output_ids()[0];
    if changed {
        drawers.output.frame(EncodeDamage::Full);
    }
    let captures = fixture.state_mut().scene_for(id).captures;
    let asked = captures
        .iter()
        .map(|c| Asked {
            cursor: c.cursor,
            since: c.since.is_some(),
            news_since: c.news_since.is_some(),
        })
        .collect();
    drawers.output.draw(captures);
    draw_offscreens(fixture, &mut drawers.images, false);
    drawers.output.complete();
    drawers.images.complete();
    fixture.state_mut().refresh_published();
    std::thread::sleep(Duration::from_millis(2));
    asked
}

/// [`iteration`] of a changed scene with one metadata cast: what it asked for, the cursor
/// its one frame told; the consumer gives its buffers back.
fn frame(fixture: &mut Fixture, drawers: &mut Drawers, stream: &FakeStream) -> (Asked, Told) {
    let asked = iteration(fixture, drawers, true);
    let queued = stream.take_queued();
    consume(fixture, stream);
    assert_eq!(asked.len(), 1, "one capture: {asked:?}");
    assert_eq!(queued.len(), 1, "one frame: {queued:?}");
    (asked[0], told(&queued[0]).expect("the cursor on the frame"))
}

/// The bytes of the image a frame tells.
fn bitmap(frame: &QueuedFrame) -> Option<Vec<u8>> {
    match &frame.meta.cursor {
        Some(CursorMeta::On {
            bitmap: Some(b), ..
        }) => Some(b.pixels.to_vec()),
        _ => None,
    }
}

/// Judgment-log 140 (J-10437, J-10440): under `embed`, a metadata cast of an output whose
/// scene shows the policy's cursor (here one that replaces the plain cursor) draws the cursor
/// tile into every frame, and every frame tells the transparent image (one pixel whose four
/// bytes are zero), its hotspot at (0, 0), where the pointer is.
#[test]
fn an_embedding_metadata_cast_draws_the_policys_cursor_and_tells_it_transparent() {
    let mut fixture = fixture_with(PolicyCursorCapture::Embed);
    declare(&mut fixture, CursorForm::Replace);
    let stream = metadata_cast(&mut fixture);
    let mut drawers = Drawers::new();
    for x in [100.0, 200.0, 300.0, 310.0] {
        fixture.pointer_at(x, 50.0);
        let asked = iteration(&mut fixture, &mut drawers, true);
        assert!(asked.iter().all(|a| a.cursor), "{x}: drawn in: {asked:?}");
        let queued = stream.take_queued();
        assert_eq!(queued.len(), 1, "{x}");
        let position = (x as i32 * 3 / 2, 75);
        assert_eq!(
            told(&queued[0]),
            Some((position, (0, 0), TRANSPARENT)),
            "{x}"
        );
        assert_eq!(bitmap(&queued[0]), Some(vec![0; 4]), "{x}");
        consume(&mut fixture, &stream);
    }
}

/// J-10441 (review 2 (b), 8 (b)): the plain cursor's image told before the policy's cursor
/// showed comes back at once on the first frame without it, and on as many frames as the
/// stream has buffers (four), then position only; the transparent image never becomes the
/// image told again.
#[test]
fn a_cast_back_from_embedding_tells_the_plain_cursor_at_once() {
    let mut fixture = fixture_with(PolicyCursorCapture::Embed);
    let stream = metadata_cast(&mut fixture);
    let mut drawers = Drawers::new();
    let (asked, cursor) = frame(&mut fixture, &mut drawers, &stream);
    assert!(!asked.cursor, "no cursor of the policy's yet");
    assert_eq!(cursor, ((150, 75), HOTSPOT, PLAIN), "the plain image");

    declare(&mut fixture, CursorForm::Replace);
    for _ in 0..2 {
        let (asked, cursor) = frame(&mut fixture, &mut drawers, &stream);
        assert!(asked.cursor);
        assert_eq!(cursor, ((150, 75), (0, 0), TRANSPARENT));
    }

    forget(&mut fixture);
    for n in 0..4 {
        let (asked, cursor) = frame(&mut fixture, &mut drawers, &stream);
        assert!(!asked.cursor, "{n}: given way");
        assert_eq!(
            cursor,
            ((150, 75), HOTSPOT, PLAIN),
            "{n}: the plain image again"
        );
    }
    let (_, cursor) = frame(&mut fixture, &mut drawers, &stream);
    assert_eq!(cursor, ((150, 75), HOTSPOT, None), "then position only");
}

/// E13, J-10441 and the plan's T3.2: a cast started while the policy's cursor shows tells
/// the transparent image first; the plain image read back meanwhile waits and comes back on
/// the frames after the policy's cursor gave way, here to kokeWM's own shape (a move's grab:
/// J-4597), and the cast embeds again once the move ends.
#[test]
fn a_cast_that_starts_embedding_tells_the_plain_cursor_when_a_grab_takes_its_place() {
    let mut fixture = Fixture::two_outputs().unwrap();
    fixture.state_mut().use_cursor_images(
        Box::new(FakeCursorTheme::with(&["default", "grabbing"])),
        24,
    );
    let (mut app, _toplevel) = mapped(&mut fixture);
    fixture.pointer_at(10.0, 20.0);
    fixture.roundtrip(&mut app).unwrap();
    policy_cursor(&mut fixture, PolicyCursorCapture::Embed);
    declare(&mut fixture, CursorForm::Replace);
    let stream = metadata_cast(&mut fixture);
    let mut drawers = Drawers::new();
    for _ in 0..2 {
        let (asked, cursor) = frame(&mut fixture, &mut drawers, &stream);
        assert!(asked.cursor);
        assert_eq!(cursor, ((15, 30), (0, 0), TRANSPARENT));
    }

    let window = fixture.state().windows().iter().map(|(id, _)| id).next();
    fixture.button(BTN_LEFT, true);
    assert!(
        fixture.state_mut().begin_interactive(
            window.expect("a window"),
            Interaction::Move,
            BTN_LEFT
        ),
        "a move"
    );
    for n in 0..4 {
        let (asked, (position, hotspot, image)) = frame(&mut fixture, &mut drawers, &stream);
        assert!(!asked.cursor, "{n}: kokeWM's shape takes the place");
        assert_eq!((position, hotspot), ((15, 30), HOTSPOT), "{n}");
        assert_eq!(image.map(|(w, h, _)| (w, h)), Some((36, 36)), "{n}");
    }
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut app).unwrap();
    let (asked, cursor) = frame(&mut fixture, &mut drawers, &stream);
    assert!(asked.cursor, "the move ended");
    assert_eq!(cursor.2, TRANSPARENT);
}

/// J-10439 (D6), modelled on the tone's switch (`capture::tests::tone`): after a switch each
/// buffer's next frame is drawn whole (and the first one is decided whole), the later ones
/// from what each buffer shows; both ways. The consumer holds the frames of each round of
/// four, so that each round draws the four buffers.
#[test]
fn an_embedding_switch_draws_each_buffer_whole_once() {
    let mut fixture = fixture_with(PolicyCursorCapture::Embed);
    let stream = metadata_cast(&mut fixture);
    let mut drawers = Drawers::new();
    let mut round = |fixture: &mut Fixture, what: &str| {
        let mut asked = Vec::new();
        let mut buffers = Vec::new();
        for _ in 0..4 {
            asked.extend(iteration(fixture, &mut drawers, true));
            buffers.extend(stream.take_queued().iter().map(|f| f.buffer));
        }
        consume(fixture, &stream);
        buffers.sort();
        buffers.dedup();
        assert_eq!(buffers.len(), 4, "{what}: the four buffers");
        asked
    };
    let asked = |cursor, since, news_since| Asked {
        cursor,
        since,
        news_since,
    };

    round(&mut fixture, "the first round");
    assert_eq!(
        round(&mut fixture, "without the policy's cursor"),
        [asked(false, true, true); 4],
        "what changed"
    );
    declare(&mut fixture, CursorForm::Replace);
    assert_eq!(
        round(&mut fixture, "the switch"),
        [
            asked(true, false, false),
            asked(true, false, true),
            asked(true, false, true),
            asked(true, false, true)
        ],
        "each buffer whole once"
    );
    assert_eq!(
        round(&mut fixture, "embedding"),
        [asked(true, true, true); 4]
    );
    forget(&mut fixture);
    assert_eq!(
        round(&mut fixture, "the switch back"),
        [
            asked(false, false, false),
            asked(false, false, true),
            asked(false, false, true),
            asked(false, false, true)
        ]
    );
    assert_eq!(round(&mut fixture, "after"), [asked(false, true, true); 4]);
}

/// J-10444 (D10): a reload switches a running cast at its next frame, without a new
/// negotiation: the configuration's change is logged (INFO) and asks for a frame, and the
/// next frame of a scene that did not change is drawn whole, with the policy's cursor (then,
/// back to `theme`, without it, telling the plain image again).
#[test]
fn a_reload_switches_a_running_casts_policy_cursor() {
    let mut fixture = fixture_with(PolicyCursorCapture::Theme);
    declare(&mut fixture, CursorForm::Replace);
    let stream = metadata_cast(&mut fixture);
    let mut drawers = Drawers::new();
    let (asked, cursor) = frame(&mut fixture, &mut drawers, &stream);
    assert!(!asked.cursor, "the theme's");
    assert_eq!(cursor, ((150, 75), HOTSPOT, PLAIN));
    iteration(&mut fixture, &mut drawers, false);
    assert!(
        stream.take_queued().is_empty(),
        "a still scene draws no frame"
    );

    for (value, embeds, cursor) in [
        (
            PolicyCursorCapture::Embed,
            true,
            ((150, 75), (0, 0), TRANSPARENT),
        ),
        (
            PolicyCursorCapture::Theme,
            false,
            ((150, 75), HOTSPOT, PLAIN),
        ),
    ] {
        let _ = fixture.state_mut().take_redraw();
        let ((), log) = capture(|| policy_cursor(&mut fixture, value));
        let lines = log.lines("the policy cursor in captures");
        assert_eq!(lines.len(), 1, "{value:?}: {log:?}");
        assert_eq!(lines[0].level, tracing::Level::INFO);
        assert_eq!(lines[0].field("by"), Some("configuration"));
        assert_eq!(
            lines[0].field("policy_cursor"),
            Some(format!("{value:?}").as_str())
        );
        assert!(fixture.state().redraw_pending(), "{value:?}: a frame asked");

        let asked = iteration(&mut fixture, &mut drawers, false);
        let queued = stream.take_queued();
        consume(&mut fixture, &stream);
        assert_eq!(
            asked
                .iter()
                .map(|a| (a.cursor, a.since))
                .collect::<Vec<_>>(),
            [(embeds, false)],
            "{value:?}: the next frame, whole"
        );
        assert_eq!(
            queued.len(),
            1,
            "{value:?}: drawn though the scene is still"
        );
        assert_eq!(told(&queued[0]), Some(cursor), "{value:?}");
    }
    assert_eq!(stream.offers().len(), 1, "no new offer");
    assert_eq!(stream.renegotiations(), 0, "no new negotiation");
}

/// The cast `id` of the first output, the cursor as `cursor`, on `streams`: placed and
/// negotiated with four memfds.
fn cast_of(
    fixture: &mut Fixture,
    streams: &FakeCastStreams,
    id: u64,
    cursor: CursorMode,
) -> FakeStream {
    let (answer, reply) = Reply::channel();
    fixture
        .state_mut()
        .start_cast(request_with(id, monitor("fixture-1"), cursor), answer);
    let stream = streams.opened().last().expect("a stream").clone();
    placed(fixture, &stream, reply, SCALED, 4);
    stream
}

/// J-10428 (D3), E8: casts of one output that hide the cursor, embed it and tell it as
/// metadata, under `embed` with the policy's cursor shown: the hidden one stays without a
/// cursor, the embedded one embeds as ever, the metadata one embeds too; only the metadata
/// one tells a cursor, the transparent image.
#[test]
fn only_the_metadata_cast_embeds_the_policys_cursor() {
    let mut fixture = fixture_with(PolicyCursorCapture::Embed);
    declare(&mut fixture, CursorForm::Replace);
    let streams = FakeCastStreams::default();
    fixture.state_mut().serve_casts(Box::new(streams.clone()));
    let casts: Vec<FakeStream> = [
        (7, CursorMode::Hidden),
        (8, CursorMode::Embedded),
        (9, CursorMode::Metadata),
    ]
    .into_iter()
    .map(|(id, cursor)| cast_of(&mut fixture, &streams, id, cursor))
    .collect();
    let mut drawers = Drawers::new();
    for _ in 0..2 {
        let asked = iteration(&mut fixture, &mut drawers, true);
        assert_eq!(
            asked.iter().map(|a| a.cursor).collect::<Vec<_>>(),
            [false, true, true],
            "hidden, embedded, metadata"
        );
        let cursors: Vec<Option<Told>> = casts
            .iter()
            .map(|stream| {
                let queued = stream.take_queued();
                assert_eq!(queued.len(), 1);
                queued[0]
                    .meta
                    .cursor
                    .as_ref()
                    .map(|_| told(&queued[0]).expect("on"))
            })
            .collect();
        assert_eq!(
            cursors,
            [None, None, Some(((150, 75), (0, 0), TRANSPARENT))],
            "only the metadata cast tells a cursor"
        );
        for stream in &casts {
            consume(&mut fixture, stream);
        }
    }
}

/// J-10428 (D3, a guard): a window's metadata cast never embeds (its offscreen has no
/// cursor tile) and tells the plain cursor, also under `embed` with the policy's cursor
/// shown over the window.
#[test]
fn a_window_metadata_cast_does_not_embed() {
    let mut fixture = Fixture::new().unwrap();
    fake_cursor(&mut fixture, 24);
    let (mut app, _toplevel) = mapped(&mut fixture);
    fixture.pointer_at(10.0, 20.0);
    fixture.roundtrip(&mut app).unwrap();
    policy_cursor(&mut fixture, PolicyCursorCapture::Embed);
    declare(&mut fixture, CursorForm::Replace);
    let id = published_window(&fixture);
    let (_streams, stream, reply) = start_of(
        &mut fixture,
        CastSource::Window { id },
        CursorMode::Metadata,
    );
    placed(&mut fixture, &stream, reply, super::WINDOW_FORMAT, 4);
    let mut drawer = FakeCaptureDrawer::new();
    for x in [10.0, 20.0] {
        fixture.pointer_at(x, 20.0);
        let jobs = fixture.state_mut().offscreen_captures(&mut |_, _, _| false);
        let mut window_captures = Vec::new();
        for job in jobs {
            drawer.frame(EncodeDamage::Full);
            if matches!(
                job.content,
                crate::elements::scene::CaptureContent::Window(_)
            ) {
                window_captures.extend(job.captures.iter().map(|c| c.cursor));
            }
            drawer.draw(job.captures);
        }
        drawer.complete();
        fixture.state_mut().refresh_published();
        assert_eq!(window_captures, [false], "{x}: the window's frame");
        let queued = stream.take_queued();
        assert_eq!(queued.len(), 1, "{x}");
        let (_, hotspot, image) = told(&queued[0]).expect("on the window");
        assert_ne!(image, TRANSPARENT, "{x}");
        assert_eq!(hotspot, (6, 8), "{x}: the plain cursor's at scale 1");
        consume(&mut fixture, &stream);
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The plan's section 4 (P2–P5): under the default `theme`, with a cursor of the policy's
/// replacing the plain one, a metadata cast embeds nothing, tells the plain cursor's image
/// once and then position only (never the transparent image), its buffers redraw what
/// changed, and the output's cursor is not stopped by more than the metadata's rule.
#[test]
fn a_metadata_cast_under_the_theme_tells_the_plain_cursor_beside_a_policys() {
    let mut fixture = fixture_with(PolicyCursorCapture::Theme);
    declare(&mut fixture, CursorForm::Replace);
    let stream = metadata_cast(&mut fixture);
    let mut drawers = Drawers::new();
    let mut told_all = Vec::new();
    let mut asked_all = Vec::new();
    for round in 0..2 {
        for n in 0..4 {
            fixture.pointer_at(100.0 + f64::from(n), 50.0);
            asked_all.extend(iteration(&mut fixture, &mut drawers, true));
            let queued = stream.take_queued();
            told_all.extend(queued.iter().map(|f| told(f).expect("on")));
            if round == 1 {
                assert!(
                    asked_all.last().is_some_and(|a| a.since),
                    "{round}/{n}: what changed"
                );
            }
        }
        consume(&mut fixture, &stream);
    }
    assert!(asked_all.iter().all(|a| !a.cursor), "{asked_all:?}");
    assert_eq!(told_all.len(), 8);
    assert_eq!(told_all[0].1, HOTSPOT);
    assert_eq!(told_all[0].2, PLAIN, "the plain image");
    assert!(
        told_all[1..]
            .iter()
            .all(|t| t.1 == HOTSPOT && t.2.is_none()),
        "then position only: {told_all:?}"
    );
    let first = fixture.output_ids()[0];
    assert_eq!(
        fixture.state().capture_on_output(first),
        PlaneCapture::NoCursor
    );
}

/// J-10442, J-10473 (review 3), E1, E3: the policy's cursor gives way at the lock (the
/// plain image is told again) and to a client's hidden cursor: then the consumer keeps the
/// transparent image it holds, no image is told, not the one an image job in flight at the
/// hiding reads back, nor the transparent one again; the cast embeds again once the
/// cursor shows.
#[test]
fn the_policys_cursor_gives_way_at_the_lock_and_to_a_hidden_cursor() {
    // The lock.
    let mut fixture = fixture_with(PolicyCursorCapture::Embed);
    declare(&mut fixture, CursorForm::Replace);
    let stream = metadata_cast(&mut fixture);
    let mut drawers = Drawers::new();
    let (asked, cursor) = frame(&mut fixture, &mut drawers, &stream);
    assert_eq!((asked.cursor, cursor.2), (true, TRANSPARENT));
    let mut locker = fixture.connect().unwrap();
    locker.lock_session().expect("a lock");
    fixture.roundtrip(&mut locker).unwrap();
    let (asked, cursor) = frame(&mut fixture, &mut drawers, &stream);
    assert!(!asked.cursor, "locked");
    assert_eq!(cursor, ((150, 75), HOTSPOT, PLAIN), "the plain image again");

    // A hidden cursor, an image job in flight when it hides.
    let mut fixture = fixture_with(PolicyCursorCapture::Embed);
    let (mut app, _toplevel) = mapped(&mut fixture);
    fixture.pointer_at(10.0, 20.0);
    fixture.roundtrip(&mut app).unwrap();
    app.set_cursor_surface((16, 16), (3, 5))
        .expect("a cursor the GPU draws");
    fixture.roundtrip(&mut app).unwrap();
    declare(&mut fixture, CursorForm::Replace);
    let stream = metadata_cast(&mut fixture);
    let mut drawers = Drawers::new();
    for _ in 0..2 {
        let (asked, cursor) = frame(&mut fixture, &mut drawers, &stream);
        assert_eq!((asked.cursor, cursor.2), (true, TRANSPARENT));
    }
    fixture.pointer_at(12.0, 20.0);
    let id = fixture.output_ids()[0];
    drawers.output.frame(EncodeDamage::Full);
    let captures = fixture.state_mut().scene_for(id).captures;
    drawers.output.draw(captures);
    let jobs = draw_offscreens(&mut fixture, &mut drawers.images, true);
    assert_eq!(jobs, [(size(24, 24), super::scale(180), "cursor surface")]);
    drawers.output.complete();
    fixture.state_mut().refresh_published();
    stream.take_queued();
    consume(&mut fixture, &stream);
    std::thread::sleep(Duration::from_millis(2));

    app.hide_cursor().expect("hidden");
    fixture.roundtrip(&mut app).unwrap();
    for n in 0..5 {
        let (asked, cursor) = frame(&mut fixture, &mut drawers, &stream);
        assert!(!asked.cursor, "{n}: hidden");
        assert_eq!(cursor, ((18, 30), (0, 0), None), "{n}: no image");
    }
    app.set_cursor_shape(crate::testkit::client::CursorShape::Default)
        .expect("shown");
    fixture.roundtrip(&mut app).unwrap();
    let (asked, cursor) = frame(&mut fixture, &mut drawers, &stream);
    assert_eq!((asked.cursor, cursor.2), (true, TRANSPARENT), "shown again");
}

/// J-10443 (D9): while a metadata cast's last frame drew the policy's cursor in, the output's
/// captures embed the cursor for its planes (the plain cursor composited, not flapping
/// between the plane and the tile at the cast's rate); once a frame does not, they show no
/// cursor again.
#[test]
fn an_embedding_metadata_cast_keeps_the_cursor_off_its_plane() {
    let mut fixture = fixture_with(PolicyCursorCapture::Embed);
    let first = fixture.output_ids()[0];
    let stream = metadata_cast(&mut fixture);
    let mut drawers = Drawers::new();
    let on_planes = |fixture: &Fixture| fixture.state().capture_on_output(first);
    frame(&mut fixture, &mut drawers, &stream);
    assert_eq!(on_planes(&fixture), PlaneCapture::NoCursor);
    declare(&mut fixture, CursorForm::Decorate);
    let (asked, _) = frame(&mut fixture, &mut drawers, &stream);
    assert!(asked.cursor);
    assert_eq!(
        on_planes(&fixture),
        PlaneCapture::Embedded,
        "while it embeds"
    );
    assert_eq!(
        fixture.state().capture_on_output(fixture.output_ids()[1]),
        PlaneCapture::None,
        "not the other output's"
    );
    forget(&mut fixture);
    frame(&mut fixture, &mut drawers, &stream);
    assert_eq!(on_planes(&fixture), PlaneCapture::NoCursor, "after");
}

/// The plan's T3.10 (a guard): the policy's cursor moving while a cast embeds it gives the
/// cast frames at its interval at most (a still scene, none until the idle resend).
#[test]
fn an_embedding_cast_is_paced_by_its_interval() {
    let mut fixture = fixture_with(PolicyCursorCapture::Embed);
    declare(&mut fixture, CursorForm::Replace);
    let (_streams, stream, reply) =
        start_of(&mut fixture, monitor("fixture-1"), CursorMode::Metadata);
    let slow = VideoFormat {
        max_fps: (5, 1),
        ..SCALED
    };
    placed(&mut fixture, &stream, reply, slow, 4);
    let mut drawers = Drawers::new();
    assert_eq!(
        iteration(&mut fixture, &mut drawers, true).len(),
        1,
        "the first"
    );
    for n in 0..5 {
        fixture.pointer_at(120.0 + f64::from(n), 50.0);
        assert!(
            iteration(&mut fixture, &mut drawers, true).is_empty(),
            "{n}: within the interval"
        );
    }
    assert_eq!(stream.take_queued().len(), 1);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(
        iteration(&mut fixture, &mut drawers, true).len(),
        1,
        "at the interval"
    );
    consume(&mut fixture, &stream);
    let deadline = fixture.state().capture_deadline().expect("the next one");
    let now = koke_time::Clock::now(&crate::app::clock::MonotonicClock);
    assert!(
        deadline.saturating_duration_since(now) > Duration::from_millis(100),
        "not before the interval: {deadline:?} {now:?}"
    );
}

/// J-10445 (D11, review 1): both end lines of a cast count the frames that drew the policy's
/// cursor in (`cursor_embedded`) and the frames that switched (`cursor_switches`): the
/// face's Stop ("a screen cast stopped", as a portal's Stop ends a share) and the end of its
/// stream ("a screen cast ended").
#[test]
fn both_end_lines_count_the_embedded_frames_and_the_switches() {
    let mut fixture = fixture_with(PolicyCursorCapture::Embed);
    let stream = metadata_cast(&mut fixture);
    let mut drawers = Drawers::new();
    frame(&mut fixture, &mut drawers, &stream);
    declare(&mut fixture, CursorForm::Replace);
    frame(&mut fixture, &mut drawers, &stream);
    frame(&mut fixture, &mut drawers, &stream);
    forget(&mut fixture);
    frame(&mut fixture, &mut drawers, &stream);
    let ((), log) = capture(|| fixture.state_mut().stop_cast(CastId::from_raw(7)));
    let stopped = log.lines("a screen cast stopped");
    assert_eq!(stopped.len(), 1, "{log:?}");
    assert_eq!(stopped[0].field("frames"), Some("4"));
    assert_eq!(stopped[0].field("cursor_embedded"), Some("2"), "{log:?}");
    assert_eq!(stopped[0].field("cursor_switches"), Some("2"), "{log:?}");

    declare(&mut fixture, CursorForm::Replace);
    let stream = metadata_cast(&mut fixture);
    frame(&mut fixture, &mut drawers, &stream);
    stream.end("the consumer left");
    let (dispatched, log) = capture(|| fixture.state_mut().dispatch_casts());
    assert!(dispatched);
    let ended = log.lines("a screen cast ended");
    assert_eq!(ended.len(), 1, "{log:?}");
    assert_eq!(ended[0].field("cursor_embedded"), Some("1"), "{log:?}");
    assert_eq!(ended[0].field("cursor_switches"), Some("0"), "{log:?}");
}
