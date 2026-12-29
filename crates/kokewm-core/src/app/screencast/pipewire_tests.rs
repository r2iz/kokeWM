// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 on a private session bus and a private PipeWire (m3-plan P5, 6.2): the ScreenCast
//! face asked as xdg-desktop-portal-gnome asks it (a client that owns the portal backend's
//! name), koke-dbus's thread, the app's casts on koke-pipewire's streams, and a consumer
//! (koke-pipewire's test reader) linked to the cast's node, which reads the frames in
//! sequence with the metadata koke-pipewire wrote (their time, damage and transform, and
//! the cursor for a consumer that draws it); the face's Stop closes the session and the
//! cast. The frames are drawn by the fake capture drawer (no GPU); the e2e draws them for
//! real.

mod cast;
mod connection;
mod reading;
mod stalled;
mod withdrawn;

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use calloop::EventLoop;
use calloop::channel::Event;
use koke_dbus::mutter::{CastId, CastRequest, CastSource, CastStarted, CursorMode};
use koke_dbus::{BusAddress, DbusConfig, DbusEvent, DbusService, Faces, Reply};
use koke_geom::{OutputFrame, Point, Scale120, Size, Transform};
use koke_pipewire::testing::{BITMAP_RGBA, ReadBitmap, ReadCursor, ReadFrame, Reader};
use koke_pipewire::{
    BufferId, ClientConfig, FormatOffer, FrameMeta, PipeWire, PipeWireRemote, StreamEvent,
    StreamOffer, VideoStream, XRGB8888,
};
use koke_render::EncodeDamage;
use koke_time::Clock as _;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue};

use super::PipeWireStreams;
use crate::app::census_keys::{SCREENCAST_BUFFERS, SCREENCAST_CASTS};
use crate::app::clock::MonotonicClock;
use crate::app::portal::{PortalBackend, PortalMessage};
use crate::testkit::daemons::{BusKind, PrivateBus, PrivatePipeWire};
use crate::testkit::fake_capture::FakeCaptureDrawer;
use crate::testkit::fake_cursor::FakeCursorTheme;
use crate::testkit::fixture::Fixture;
use crate::testkit::sandbox::{Sandbox, SandboxDir};

const TIMEOUT: Duration = Duration::from_secs(20);
const SCREEN_CAST: &str = "org.gnome.Mutter.ScreenCast";
const SCREEN_CAST_PATH: &str = "/org/gnome/Mutter/ScreenCast";
const SESSION: &str = "org.gnome.Mutter.ScreenCast.Session";
const STREAM: &str = "org.gnome.Mutter.ScreenCast.Stream";
const PORTAL_BACKEND: &str = "org.freedesktop.impl.portal.desktop.gnome";
/// The frames the reader reads before the session stops.
const FRAMES: usize = 30;

type Props = HashMap<String, OwnedValue>;

/// A fresh sandbox of `test` (short: its sockets' paths must fit a unix address).
fn sandbox(test: &str) -> Sandbox {
    Sandbox::for_test(test).expect("a sandbox")
}

/// The clients' configuration of `pipewire` (the private one, without the realtime module).
fn client_config(pipewire: &PrivatePipeWire) -> ClientConfig {
    let dir = pipewire
        .env()
        .into_iter()
        .find(|(var, _)| *var == "PIPEWIRE_CONFIG_DIR")
        .map(|(_, dir)| dir)
        .expect("the clients' configuration directory");
    ClientConfig::File(Path::new(&dir).join("client.conf"))
}

/// What the portal backend's stand-in saw.
#[derive(Debug)]
enum Report {
    /// The stream's node, and its parameters.
    Started(u32, Props),
    /// The session closed.
    Closed,
    Failed(String),
}

/// The portal backend's stand-in: owns the backend's name, records the monitor
/// `fixture-1` with the cursor as `cursor_mode` (Mutter's: 1 embedded, 2 metadata), starts,
/// waits for the node; then, told to, stops and waits for the session's end.
fn portal_backend(
    address: BusAddress,
    cursor_mode: u32,
    reports: mpsc::Sender<Report>,
    stop: mpsc::Receiver<()>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let run = || -> zbus::Result<()> {
            let conn = zbus::blocking::connection::Builder::address(address.as_str())?.build()?;
            conn.request_name(PORTAL_BACKEND)?;
            let reply = conn.call_method(
                Some(SCREEN_CAST),
                SCREEN_CAST_PATH,
                Some(SCREEN_CAST),
                "CreateSession",
                &(Props::new(),),
            )?;
            let session: OwnedObjectPath = reply.body().deserialize()?;
            let cursor: Props = [("cursor-mode".to_owned(), OwnedValue::from(cursor_mode))].into();
            let reply = conn.call_method(
                Some(SCREEN_CAST),
                session.as_str(),
                Some(SESSION),
                "RecordMonitor",
                &("fixture-1", cursor),
            )?;
            let stream: OwnedObjectPath = reply.body().deserialize()?;
            let added = zbus::MatchRule::builder()
                .msg_type(zbus::message::Type::Signal)
                .interface(STREAM)?
                .member("PipeWireStreamAdded")?
                .path(ObjectPath::try_from(stream.as_str())?)?
                .build();
            let mut added = zbus::blocking::MessageIterator::for_match_rule(added, &conn, None)?;
            let closed = zbus::MatchRule::builder()
                .msg_type(zbus::message::Type::Signal)
                .interface(SESSION)?
                .member("Closed")?
                .build();
            let mut closed = zbus::blocking::MessageIterator::for_match_rule(closed, &conn, None)?;
            let properties = zbus::blocking::fdo::PropertiesProxy::builder(&conn)
                .destination(SCREEN_CAST)?
                .path(stream.as_str())?
                .build()?;
            let parameters: Props = properties
                .get(STREAM.try_into()?, "Parameters")?
                .try_into()
                .map_err(zbus::Error::Variant)?;
            conn.call_method(
                Some(SCREEN_CAST),
                session.as_str(),
                Some(SESSION),
                "Start",
                &(),
            )?;
            let node: u32 = match added.next().transpose()? {
                Some(message) => message.body().deserialize()?,
                None => return Err(zbus::Error::Failure("no node".into())),
            };
            let _ = reports.send(Report::Started(node, parameters));
            if stop.recv_timeout(TIMEOUT).is_err() {
                return Ok(());
            }
            conn.call_method(
                Some(SCREEN_CAST),
                session.as_str(),
                Some(SESSION),
                "Stop",
                &(),
            )?;
            if closed.next().transpose()?.is_some() {
                let _ = reports.send(Report::Closed);
            }
            Ok(())
        };
        if let Err(e) = run() {
            let _ = reports.send(Report::Failed(e.to_string()));
        }
    })
}

/// What a cast read by a consumer came to.
struct CastRead {
    frames: Vec<ReadFrame>,
}

/// Casts the fixture's `fixture-1` (made by `fixture`, its cursor as `cursor_mode`) through
/// the face on a private bus to a consumer on a private PipeWire (asking for the cursor's
/// metadata if `cursor`), which reads [`FRAMES`] frames before the session stops. Each turn
/// the output shows something new; the cursor's image is drawn once. Checks what every
/// cast checks: the monitor's parameters, the frames in sequence without a gap and filling
/// their buffers, the session's end and the census.
fn cast_to_a_reader(
    test: &str,
    mut fixture: Fixture,
    cursor_mode: u32,
    cursor: bool,
    fourcc: u32,
) -> CastRead {
    let sandbox = sandbox(test);
    let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
    let pipewire = PrivatePipeWire::start(&sandbox).expect("a PipeWire");
    let remote = PipeWireRemote::new(sandbox.pipewire_remote()).unwrap();
    let config = client_config(&pipewire);
    assert!(
        sandbox.dir(SandboxDir::Runtime).join("pipewire-0").exists(),
        "the sandbox's PipeWire listens"
    );

    fixture
        .state_mut()
        .serve_casts(Box::new(PipeWireStreams::new(
            remote.clone(),
            config.clone(),
        )));
    let mut event_loop: EventLoop<'static, Fixture> = EventLoop::try_new().expect("a loop");
    let (sender, channel) = calloop::channel::channel();
    event_loop
        .handle()
        .insert_source(channel, |event, _, fixture: &mut Fixture| {
            if let Event::Msg(PortalMessage::Query(query)) = event {
                fixture.state_mut().answer_portal(query);
            }
        })
        .expect("the channel's source");
    let address = BusAddress::parse(bus.address().to_str().unwrap()).unwrap();
    let (events_tx, events) = mpsc::channel();
    let (service, handle) = DbusService::start(
        DbusConfig::new(Some(address.clone()), Faces::all()),
        Arc::new(PortalBackend::new(sender)),
        move |event| {
            let _ = events_tx.send(event);
        },
        |_| {},
    )
    .expect("the D-Bus thread");
    fixture.state_mut().link_portal(handle);
    assert_eq!(events.recv_timeout(TIMEOUT), Ok(DbusEvent::Ready));

    let reader_pw = PipeWire::connect(&remote, &config).expect("the reader's connection");
    let accepts = StreamOffer {
        width: 1280,
        height: 800,
        sizes: None,
        max_fps: 60,
        formats: vec![FormatOffer {
            fourcc,
            modifiers: Vec::new(),
        }],
        cursor,
    };
    let mut reader =
        Reader::new(&reader_pw, "kokewm-test-reader", &accepts, false).expect("a reader");

    let (reports_tx, reports) = mpsc::channel();
    let (stop_tx, stop) = mpsc::channel();
    let client = portal_backend(address, cursor_mode, reports_tx, stop);

    let mut drawer = FakeCaptureDrawer::new();
    drawer.set_hdr(fixture.state().config().capture.pipewire_hdr);
    let mut images = FakeCaptureDrawer::new();
    let id = fixture.output_id();
    let start = MonotonicClock.now();
    let mut linked = false;
    let mut node = None;
    let mut frames = Vec::new();
    let mut closed = false;
    while MonotonicClock.now().saturating_duration_since(start) < TIMEOUT {
        event_loop
            .dispatch(Some(Duration::from_millis(1)), &mut fixture)
            .expect("a dispatch");
        fixture.state_mut().dispatch_casts();
        reader_pw.dispatch().expect("the reader's dispatch");
        // The output shows something new at each turn; what is due rides its frame. The
        // offscreens (the cursor's image) draw what they are asked.
        drawer.frame(EncodeDamage::Full);
        let captures = fixture.state_mut().scene_for(id).captures;
        drawer.draw(captures);
        for job in fixture.state_mut().offscreen_captures(&mut |_, _, _| false) {
            images.paint_blank(job.size);
            images.draw(job.captures);
        }
        drawer.complete();
        images.complete();
        fixture.state_mut().refresh_published();
        match reports.try_recv() {
            Ok(Report::Started(n, parameters)) => {
                assert_eq!(
                    <(i32, i32)>::try_from(parameters["size"].try_clone().unwrap()).unwrap(),
                    (1280, 800),
                    "the monitor's logical size"
                );
                assert_eq!(
                    <(i32, i32)>::try_from(parameters["position"].try_clone().unwrap()).unwrap(),
                    (0, 0)
                );
                node = Some(n);
            }
            Ok(Report::Closed) => closed = true,
            Ok(Report::Failed(why)) => panic!("the portal backend failed: {why}"),
            Err(_) => {}
        }
        if let (Some(node), false, Some(_)) = (node, linked, reader.node()) {
            reader.link(node).expect("a link");
            linked = true;
        }
        let received = reader.take_frames();
        if !received.is_empty() {
            assert_eq!(reader.format().unwrap().fourcc, fourcc);
        }
        frames.extend(received);
        if frames.len() >= FRAMES && !closed && fixture.census().count(SCREENCAST_CASTS) == 1 {
            let _ = stop_tx.send(());
        }
        if closed && fixture.census().count(SCREENCAST_CASTS) == 0 {
            break;
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert!(reader.ended().is_none(), "{:?}", reader.ended());
    assert!(frames.len() >= FRAMES, "{} frames read", frames.len());
    let seqs: Vec<u64> = frames.iter().map(|f| f.seq.expect("a header")).collect();
    let gaps = seqs.windows(2).filter(|w| w[1] != w[0] + 1).count();
    assert_eq!(gaps, 0, "{seqs:?}");
    assert!(
        frames.iter().all(|f| f.size == 1280 * 4 * 800),
        "{frames:?}"
    );
    assert!(closed, "the session closed");
    assert_eq!(fixture.census().count(SCREENCAST_BUFFERS), 0);
    client.join().expect("the client");
    drop(reader);
    drop(reader_pw);
    drop(service);
    fixture.state_mut().refresh_published();
    assert_eq!(fixture.census().count(SCREENCAST_CASTS), 0);
    assert!(pipewire.devices().expect("its descriptors").is_empty());
    CastRead { frames }
}

/// m3-plan P5 and 6.3 on a private bus and PipeWire: the face's cast of an output streams
/// its frames to a consumer linked to its node, in sequence with no gap; the stream's
/// parameters place the monitor; Stop closes the session, ends the cast and lets go of its
/// buffers. The metadata koke-pipewire writes reaches the consumer (CP-M3-2 F2-7): each
/// frame's time after the one before, its damage (the whole frame: the fake drawer changes
/// everything), the output's transform (turned 180°), and no cursor (it is embedded).
#[test]
fn a_cast_streams_to_a_linked_consumer_without_gaps_on_a_private_pipewire() {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.change_output(
        OutputFrame::new(
            Point::new(0, 0),
            Size::new(1280, 800).unwrap(),
            Scale120::ONE,
            Transform::_180,
        )
        .unwrap(),
    );
    let read = cast_to_a_reader("p5", fixture, 1, true, XRGB8888);
    let pts: Vec<i64> = read
        .frames
        .iter()
        .map(|f| f.pts_ns.expect("a header"))
        .collect();
    assert!(
        pts.windows(2).all(|w| w[0] < w[1]),
        "each frame's time after the one before: {pts:?}"
    );
    assert!(pts[0] > 0, "the monotonic clock's time");
    for frame in &read.frames {
        assert_eq!(
            frame.damage.as_deref(),
            Some(&[(0, 0, 1280, 800)][..]),
            "{frame:?}"
        );
        assert_eq!(frame.transform, Some(2), "turned 180°: {frame:?}");
        assert_eq!(frame.cursor, None, "an embedded cursor has no metadata");
    }
}

/// CP-M3-2 F2-5 on a private PipeWire: a cast whose consumer draws the cursor itself
/// (cursor-mode 2) tells the cursor's metadata koke-pipewire wrote: on every frame the
/// cursor's id, where its hotspot is and the hotspot in its image; the image (RGBA, the
/// theme's at the output's scale) on the first frame only, since it never changes.
#[test]
fn a_metadata_cast_tells_the_consumer_the_cursor_on_a_private_pipewire() {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture
        .state_mut()
        .use_cursor_images(Box::new(FakeCursorTheme::with(&["default"])), 24);
    fixture.pointer_at(100.0, 50.0);
    let read = cast_to_a_reader("p5-cursor", fixture, 2, true, XRGB8888);
    let first = read.frames[0].cursor.clone().expect("a cursor's metadata");
    let Some(ReadBitmap {
        format,
        width,
        height,
        stride,
        pixels,
    }) = first.bitmap
    else {
        panic!("the first frame carries the image: {first:?}");
    };
    assert_eq!(format, BITMAP_RGBA);
    assert_eq!((width, height, stride), (24, 24, 96));
    assert_eq!(pixels.map(|p| p.len()), Some(24 * 24 * 4));
    for frame in &read.frames {
        let cursor = frame.cursor.as_ref().expect("a cursor's metadata");
        assert_eq!(
            (cursor.id, cursor.position, cursor.hotspot),
            (1, (100, 50), (6, 8)),
            "{frame:?}"
        );
    }
    let later: Vec<&ReadCursor> = read.frames[1..]
        .iter()
        .filter_map(|f| f.cursor.as_ref())
        .filter(|c| c.bitmap.is_some())
        .collect();
    assert!(later.is_empty(), "the image only once: {later:?}");
}

/// A connection to PipeWire with a stream on it closes without touching memory PipeWire
/// freed: its listeners go before the core they listen to (koke-pipewire's drop order). An
/// error shows under valgrind (`--error-exitcode`), not in a plain run: the review saw an
/// invalid write in `spa_hook_remove` after `pw_core_disconnect`.
#[test]
fn a_pipewire_connection_and_its_stream_close_cleanly() {
    let sandbox = sandbox("p5-close");
    let pipewire = PrivatePipeWire::start(&sandbox).expect("a PipeWire");
    let remote = PipeWireRemote::new(sandbox.pipewire_remote()).unwrap();
    let config = client_config(&pipewire);
    let connection = PipeWire::connect(&remote, &config).expect("a connection");
    let offer = StreamOffer {
        width: 64,
        height: 64,
        sizes: None,
        max_fps: 60,
        formats: vec![FormatOffer {
            fourcc: XRGB8888,
            modifiers: Vec::new(),
        }],
        cursor: false,
    };
    let mut stream = connection
        .video_stream(
            "kokewm-test-close",
            offer,
            Box::new(super::allocator::CastAllocator::memfds()),
        )
        .expect("a stream");
    // Turns, not the app's clock: rustix's vDSO lookup does not run under valgrind.
    for _ in 0..TIMEOUT.as_millis() {
        if stream.node().is_some() {
            break;
        }
        connection.dispatch().expect("a dispatch");
        let _ = stream.events();
        thread::sleep(Duration::from_millis(1));
    }
    assert!(stream.node().is_some(), "the stream's node is placed");
    drop(stream);
    connection.dispatch().expect("a dispatch");
    drop(connection);
    assert!(pipewire.devices().expect("its descriptors").is_empty());
}

#[test]
fn hdr_monitor_negotiates_pq_or_legacy_sdr_on_a_private_pipewire() {
    for (name, format) in [("pq", koke_pipewire::XRGB2101010), ("legacy", XRGB8888)] {
        let mut fixture = Fixture::new().unwrap();
        let id = fixture.output_id();
        fixture
            .state_mut()
            .use_config(crate::config::parse("[capture]\npipewire_hdr = true").unwrap());
        fixture
            .state_mut()
            .output_color_presented(id, koke_color::ImageDescription::windows_bt2100());
        fixture.state_mut().probe_hdr_casts(|_| true);
        cast_to_a_reader(name, fixture, 1, false, format);
    }
}

/// ADR-051: once the frames of a consumer paused in the middle of them are taken back it gets
/// none of them, though a cycle had handed one over, but every one queued after, and no buffer
/// without a frame. Taken back while it runs, no buffer is lost.
#[test]
fn a_consumer_never_gets_the_frames_taken_back_on_a_private_pipewire() {
    let sandbox = sandbox("p5-taken-back");
    let pipewire = PrivatePipeWire::start(&sandbox).expect("a PipeWire");
    let remote = PipeWireRemote::new(sandbox.pipewire_remote()).unwrap();
    let config = client_config(&pipewire);
    let connection = PipeWire::connect(&remote, &config).expect("a connection");
    let reader_pw = PipeWire::connect(&remote, &config).expect("the reader's connection");
    let offer = StreamOffer {
        width: 64,
        height: 64,
        sizes: None,
        max_fps: 60,
        formats: vec![FormatOffer {
            fourcc: XRGB8888,
            modifiers: Vec::new(),
        }],
        cursor: false,
    };
    let allocator = Box::new(super::allocator::CastAllocator::memfds());
    let mut stream = connection
        .video_stream("kokewm-test-taken-back", offer.clone(), allocator)
        .expect("a stream");
    let mut reader = Reader::new(&reader_pw, "kokewm-test-reader", &offer, false).expect("one");
    let mut free = Vec::new();
    let turn = |stream: &mut VideoStream, free: &mut Vec<BufferId>| {
        connection.dispatch().expect("a dispatch");
        reader_pw.dispatch().expect("the reader's dispatch");
        for event in stream.events() {
            match event {
                StreamEvent::Free(id) => free.push(id),
                StreamEvent::Removed(id) => free.retain(|f| *f != id),
                StreamEvent::FormatLost => free.clear(),
                _ => {}
            }
        }
        thread::sleep(Duration::from_millis(1));
    };
    let turns = 0..TIMEOUT.as_millis();
    for _ in turns.clone() {
        if stream.node().is_some() && reader.node().is_some() {
            break;
        }
        turn(&mut stream, &mut free);
    }
    reader
        .link(stream.node().expect("the stream's node"))
        .expect("a link");
    let queue = |stream: &mut VideoStream, free: &mut Vec<BufferId>| {
        let id = free.pop()?;
        Some(stream.queue(id, &FrameMeta::default()).expect("queued"))
    };
    let mut seen = 0;
    for n in turns.clone() {
        if seen >= 20 {
            break;
        }
        turn(&mut stream, &mut free);
        if reader.streaming() {
            if queue(&mut stream, &mut free).is_none() {
                stream.recycle();
            } else if n % 3 == 0 {
                stream.take_back();
            }
        }
        seen += reader.take_frames().len();
    }
    assert!(seen >= 20, "{seen} frames: every buffer comes round");

    for round in 0..20 {
        let taken_back = round % 4 != 0;
        for _ in 0..10 {
            turn(&mut stream, &mut free);
            queue(&mut stream, &mut free);
        }
        reader.set_active(false).expect("paused");
        // In some rounds they are taken back before the stream hears of the pause, and only then.
        let unheard = taken_back && round % 2 == 1;
        if unheard {
            for _ in 0..5 {
                reader_pw.dispatch().expect("the reader's dispatch");
                thread::sleep(Duration::from_millis(1));
            }
            stream.take_back();
        } else {
            // Some queue frames after the pause, some leave time for the cycles.
            for _ in 0..round % 5 * 4 {
                turn(&mut stream, &mut free);
                queue(&mut stream, &mut free);
            }
        }
        for _ in 0..10 {
            turn(&mut stream, &mut free);
        }
        assert!(!reader.streaming());
        reader.take_frames();
        let mut new = None;
        if taken_back {
            if !unheard {
                stream.take_back();
            }
            // Now and then a frame is queued as soon as it can be, before the consumer goes on.
            for _ in 0..round % 3 * 10 {
                turn(&mut stream, &mut free);
                new = new.or_else(|| queue(&mut stream, &mut free));
            }
        }
        reader.set_active(true).expect("on");
        let mut got = Vec::new();
        for n in turns.clone() {
            turn(&mut stream, &mut free);
            if n % 8 == 7 && reader.streaming() {
                match queue(&mut stream, &mut free) {
                    Some(seq) if taken_back => _ = new.get_or_insert(seq),
                    Some(_) => {}
                    None => stream.recycle(),
                }
            }
            got.extend(reader.take_frames().iter().filter_map(|f| f.seq));
            if got.len() >= 4 {
                break;
            }
        }
        assert!(got.len() >= 4, "round {round}: it goes on: {got:?}");
        if let Some(new) = new {
            let after: Vec<u64> = (new..).take(got.len()).collect();
            assert_eq!(got, after, "round {round}");
        }
    }
    assert!(reader.ended().is_none(), "{:?}", reader.ended());
    drop(reader);
    drop(stream);
}

/// ADR-051: the size of a virtual monitor is its consumer's. One that takes any size but would
/// rather have one of those offered gets that; one whose wish is smaller than a monitor (a
/// placeholder) gets 1920x1080.
#[test]
fn a_consumer_chooses_the_size_of_a_virtual_monitor_on_a_private_pipewire() {
    let sandbox = sandbox("p5-virtual");
    let pipewire = PrivatePipeWire::start(&sandbox).expect("a PipeWire");
    let remote = PipeWireRemote::new(sandbox.pipewire_remote()).unwrap();
    let config = client_config(&pipewire);
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.state_mut().allow_virtual_monitors(true);
    let streams = PipeWireStreams::new(remote.clone(), config.clone());
    fixture.state_mut().serve_casts(Box::new(streams));
    let reader_pw = PipeWire::connect(&remote, &config).expect("the reader's connection");
    for (n, wish, taken) in [(1, (320, 240), (1920, 1080)), (2, (800, 600), (800, 600))] {
        let id = CastId::from_raw(n);
        let (answer, reply) = Reply::channel();
        let request = CastRequest {
            id,
            source: CastSource::Virtual,
            cursor: CursorMode::Hidden,
        };
        fixture.state_mut().start_cast(request, answer);
        let accepts = StreamOffer {
            width: wish.0,
            height: wish.1,
            sizes: None,
            max_fps: 60,
            formats: vec![FormatOffer {
                fourcc: XRGB8888,
                modifiers: Vec::new(),
            }],
            cursor: false,
        };
        let mut reader = Reader::new(&reader_pw, "kokewm-test-reader", &accepts, false)
            .expect("a reader that takes any size, this one first");
        let mut started = Some(thread::spawn(move || reply.wait_blocking(TIMEOUT)));
        let mut wanted = None;
        for _ in 0..TIMEOUT.as_millis() {
            fixture.state_mut().dispatch_casts();
            reader_pw.dispatch().expect("the reader's dispatch");
            if reader.node().is_some()
                && let Some(answered) = started.take_if(|waits| waits.is_finished())
            {
                let CastStarted { node } = answered.join().expect("it waits").expect("started");
                reader.link(node).expect("a link");
            }
            let mut outputs = fixture.state().virtual_outputs().iter();
            wanted = outputs.next().map(|(_, wanted)| wanted.mode.size);
            if wanted.is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        let size = wanted.expect("an output is wanted");
        assert_eq!((size.w(), size.h()), taken, "for {wish:?}");
        fixture.state_mut().stop_cast(id);
        assert!(fixture.state().virtual_outputs().is_empty());
        drop(reader);
    }
}
