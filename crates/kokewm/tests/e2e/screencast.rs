// SPDX-License-Identifier: GPL-3.0-or-later
//! m3-plan P5's e2e: kokewm's headless backend publishes the ScreenCast face on the
//! sandbox's private session bus and streams on its private PipeWire. The test plays the
//! portal backend (it owns the backend's name and calls the face directly, as
//! xdg-desktop-portal-gnome would), and a consumer of its own (koke-pipewire's test reader)
//! links itself to the cast's node and reads the frames: their sequence numbers have no gap
//! (m3-plan 6.3), their times rise, they tell the output's transform and damage, and their
//! size is the output's. Where the reader maps a frame (memfds, LINEAR dmabufs) it checks
//! what kokewm drew: the moving debug scene changes the frames, and every sampled pixel
//! that changed since the frame before lies in the frame's damage (CP-M3-2 F2-7). Stop
//! closes the session and lets go of the cast; kokewm then exits cleanly with the census
//! check.
//!
//! The smoke streams a 60 Hz output for a few seconds as memfds, as dmabufs (4_TILED or
//! LINEAR, kokewm's choice) and as LINEAR dmabufs, whose consumer draws the cursor (the
//! frames tell it: off the output, as no pointer is there); and a minimized window's cast
//! (`RecordWindow`, F2-6), its frames from the window's offscreen, until the window goes
//! and the session closes. The full tier streams 4K at 60 Hz for ten minutes (m3-plan P5).

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

use koke_pipewire::testing::{ReadFrame, Reader};
use koke_pipewire::{
    ClientConfig, FormatOffer, Memory, PipeWire, PipeWireRemote, StreamOffer, VideoFormat, XRGB8888,
};
use kokewm_core::testkit::client::ShmContents;
use kokewm_core::testkit::daemons::{BusKind, PrivateBus, PrivatePipeWire};
use kokewm_core::testkit::sandbox::SandboxDir;
use nix::sys::signal::Signal;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

use crate::artifacts::Artifacts;
use crate::deadline::{Deadline, poll};
use crate::headless::{HeadlessSession, census_count};
use crate::kokewm::{Kokewm, Launch, Sandboxed};

const SCREEN_CAST: &str = "org.gnome.Mutter.ScreenCast";
const SCREEN_CAST_PATH: &str = "/org/gnome/Mutter/ScreenCast";
const SESSION: &str = "org.gnome.Mutter.ScreenCast.Session";
const STREAM: &str = "org.gnome.Mutter.ScreenCast.Stream";
const INTROSPECT: &str = "org.gnome.Shell.Introspect";
const INTROSPECT_PATH: &str = "/org/gnome/Shell/Introspect";
const PORTAL_BACKEND: &str = "org.freedesktop.impl.portal.desktop.gnome";
/// Mutter's `cursor-mode`s.
const CURSOR_EMBEDDED: u32 = 1;
const CURSOR_METADATA: u32 = 2;
const CURSOR_HIDDEN: u32 = 0;
/// kokewm's configuration: the faces on (a headless kokewm publishes none by default).
const CONFIG: &str = "[ime]\nenabled = false\n\n[portal]\nmutter = true\n";
/// How long the face may take to appear, and the cast to start or stop.
const TIMEOUT: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(20);
/// How long kokewm may take to exit once asked to.
const EXIT_TIMEOUT: Duration = Duration::from_secs(20);
/// LINEAR, the modifier every consumer that maps a dmabuf takes.
const LINEAR: u64 = 0;
/// Intel's 4_TILED: a consumer that imports dmabufs into its GPU (OBS) takes it too, and
/// kokewm prefers it on Intel (m3-plan 3 の 18), so that the tiled path is drawn there.
const I915_4_TILED: u64 = 0x0100_0000_0000_0009;

type Props = std::collections::HashMap<String, OwnedValue>;

/// A headless session with a private session bus and PipeWire, whose kokewm is told the
/// PipeWire (`PIPEWIRE_REMOTE`, and the clients' configuration).
struct CastSession {
    pipewire: PrivatePipeWire,
    bus: PrivateBus,
    headless: HeadlessSession,
}

impl CastSession {
    fn start() -> Self {
        let headless = HeadlessSession::start();
        let sandbox = headless.sandbox();
        let bus = PrivateBus::start(sandbox, BusKind::Session, &[]).expect("a private bus");
        let pipewire = PrivatePipeWire::start(sandbox).expect("a private PipeWire");
        let config = sandbox.dir(SandboxDir::Config).join("kokewm/config.toml");
        fs::write(config, CONFIG).expect("kokewm's configuration");
        Self {
            pipewire,
            bus,
            headless,
        }
    }

    fn address(&self) -> String {
        self.bus.address().to_str().expect("UTF-8").to_owned()
    }

    fn remote(&self) -> PipeWireRemote {
        PipeWireRemote::new(self.pipewire.remote()).expect("an absolute socket")
    }

    fn client_config(&self) -> PathBuf {
        let dir: OsString = self
            .pipewire
            .env()
            .into_iter()
            .find(|(var, _)| *var == "PIPEWIRE_CONFIG_DIR")
            .map(|(_, dir)| dir)
            .expect("the clients' configuration");
        Path::new(&dir).join("client.conf")
    }
}

impl Sandboxed for CastSession {
    fn command(&self, program: &OsStr) -> Command {
        let mut command = self.headless.command(program);
        command.envs(self.pipewire.env());
        command
    }

    fn runtime_dir(&self) -> &Path {
        self.headless.runtime_dir()
    }

    fn assert_in_sandbox(&self, command: &Command) {
        self.headless.assert_in_sandbox(command);
    }
}

/// The portal backend's stand-in on the session's bus.
struct Backend {
    conn: zbus::blocking::Connection,
}

impl Backend {
    /// Connects, and waits for kokewm's ScreenCast face before it takes the backend's name.
    fn connect(address: &str) -> Self {
        let conn = zbus::blocking::connection::Builder::address(address)
            .and_then(|b| b.build())
            .expect("a connection to the private bus");
        let dbus = zbus::blocking::fdo::DBusProxy::new(&conn).expect("the bus's proxy");
        let published = poll(TIMEOUT, POLL, || {
            dbus.name_has_owner(SCREEN_CAST.try_into().ok()?)
                .ok()
                .filter(|owned| *owned)
        });
        assert!(published.is_some(), "kokewm published no ScreenCast face");
        conn.request_name(PORTAL_BACKEND)
            .expect("the backend's name");
        Self { conn }
    }

    fn call<B>(&self, path: &str, interface: &str, method: &str, body: &B) -> zbus::Message
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
    {
        self.conn
            .call_method(Some(SCREEN_CAST), path, Some(interface), method, body)
            .unwrap_or_else(|e| panic!("{interface}.{method}: {e}"))
    }

    /// A session casting the monitor on `connector` (the cursor as `cursor_mode`), started:
    /// the session's path and the stream's node.
    fn cast(&self, connector: &str, cursor_mode: u32) -> (String, u32) {
        let session = self.session();
        let cursor: Props = [("cursor-mode".to_owned(), OwnedValue::from(cursor_mode))].into();
        let reply = self.call(
            session.as_str(),
            SESSION,
            "RecordMonitor",
            &(connector, cursor),
        );
        let stream: OwnedObjectPath = reply.body().deserialize().expect("a stream");
        let node = self.start(&session, &stream);
        (session.as_str().to_owned(), node)
    }

    /// A session casting the window `GetWindows` published as `window` (the cursor
    /// hidden), started: the session's path and the stream's node.
    fn cast_window(&self, window: u64) -> (String, u32) {
        let session = self.session();
        let properties: Props = [
            ("window-id".to_owned(), OwnedValue::from(window)),
            ("cursor-mode".to_owned(), OwnedValue::from(CURSOR_HIDDEN)),
        ]
        .into();
        let reply = self.call(session.as_str(), SESSION, "RecordWindow", &(properties,));
        let stream: OwnedObjectPath = reply.body().deserialize().expect("a stream");
        let node = self.start(&session, &stream);
        (session.as_str().to_owned(), node)
    }

    /// A new session's path.
    fn session(&self) -> OwnedObjectPath {
        let reply = self.call(
            SCREEN_CAST_PATH,
            SCREEN_CAST,
            "CreateSession",
            &(Props::new(),),
        );
        reply.body().deserialize().expect("a session")
    }

    /// The ids `Introspect.GetWindows` publishes the windows by (without the switchable
    /// share, which is listed as one: ADR-051).
    fn windows(&self) -> Vec<u64> {
        let reply = self
            .conn
            .call_method(
                Some(INTROSPECT),
                INTROSPECT_PATH,
                Some(INTROSPECT),
                "GetWindows",
                &(),
            )
            .unwrap_or_else(|e| panic!("{INTROSPECT}.GetWindows: {e}"));
        let windows: std::collections::HashMap<u64, Props> =
            reply.body().deserialize().expect("the windows");
        windows.into_keys().filter(|id| *id != u64::MAX).collect()
    }

    /// A match of `session`'s `Closed` signal, made before what closes it.
    fn closed(&self, session: &str) -> zbus::blocking::MessageIterator {
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface(SESSION)
            .and_then(|r| r.member("Closed"))
            .and_then(|r| r.path(session))
            .expect("a match rule")
            .build();
        zbus::blocking::MessageIterator::for_match_rule(rule, &self.conn, None)
            .expect("the session's end")
    }

    /// Starts `session` and waits for `stream`'s node.
    fn start(&self, session: &OwnedObjectPath, stream: &OwnedObjectPath) -> u32 {
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface(STREAM)
            .and_then(|r| r.member("PipeWireStreamAdded"))
            .and_then(|r| r.path(stream.as_str()))
            .expect("a match rule")
            .build();
        let mut added = zbus::blocking::MessageIterator::for_match_rule(rule, &self.conn, None)
            .expect("the node's signal");
        self.call(session.as_str(), SESSION, "Start", &());
        added
            .next()
            .expect("the node's signal")
            .expect("a message")
            .body()
            .deserialize()
            .expect("a node id")
    }

    /// Stops the session and waits for its end.
    fn stop(&self, session: &str) {
        let mut closed = self.closed(session);
        self.call(session, SESSION, "Stop", &());
        assert!(closed.next().is_some(), "the session closed");
    }
}

/// What memory a reader takes.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Accepts {
    /// memfds only.
    Memfd,
    /// dmabufs of LINEAR or 4_TILED, kokewm's choice (4_TILED on Intel), else memfds.
    Dmabuf,
    /// LINEAR dmabufs only (which the reader maps, as the producer says it may), else
    /// memfds.
    LinearDmabuf,
}

impl Accepts {
    /// The memory a reader that took a format of this kind holds, checked against the
    /// format it took: whether its frames are mapped.
    fn mapped(self, format: Option<VideoFormat>) -> bool {
        let memory = format.expect("the reader took a format").memory;
        match self {
            Self::Memfd => {
                assert_eq!(memory, Memory::Memfd, "the memory taken");
                true
            }
            Self::Dmabuf => {
                let Memory::Dmabuf { modifier } = memory else {
                    panic!("dmabufs are taken: {memory:?}");
                };
                assert!([LINEAR, I915_4_TILED].contains(&modifier), "{modifier:#x}");
                modifier == LINEAR
            }
            Self::LinearDmabuf => {
                assert_eq!(
                    memory,
                    Memory::Dmabuf { modifier: LINEAR },
                    "the memory taken"
                );
                true
            }
        }
    }
}

/// What a reader read of a cast.
pub(crate) struct Read {
    pub(crate) frames: Vec<ReadFrame>,
    pub(crate) format: Option<VideoFormat>,
    pub(crate) ended: Option<String>,
    /// The reader's stalls: its thread looked at the stream more than [`STALL`] after its
    /// look before.
    pub(crate) stalls: Vec<Stall>,
}

/// A stall of a reader's thread (a loaded machine's): PipeWire hands it the latest frame
/// when it looks again, the frames queued meanwhile given back unread (a stall of 50 ms
/// lost 2 frames of a 60 Hz cast).
#[derive(Copy, Clone, Debug)]
pub(crate) struct Stall {
    /// The sequence number of the first frame the reader took after it.
    pub(crate) then: Option<u64>,
    /// How long the reader did not look.
    pub(crate) length: Duration,
}

/// The longest a reader may not look at its stream without missing a frame: a frame at 60
/// Hz.
const STALL: Duration = Duration::from_nanos(16_666_667);

/// Reads the cast on `node` for `length` on its own thread (PipeWire's objects stay on it):
/// a consumer of `width` x `height` XRGB frames, as dmabufs (4_TILED or LINEAR, kokewm's
/// choice) when `dmabuf`.
pub(crate) fn read_cast(
    remote: PipeWireRemote,
    config: PathBuf,
    node: u32,
    size: (u32, u32),
    dmabuf: bool,
    length: Duration,
) -> thread::JoinHandle<Read> {
    let accepts = if dmabuf {
        Accepts::Dmabuf
    } else {
        Accepts::Memfd
    };
    read_cast_as(remote, config, node, size, (accepts, false), length, &[])
}

/// As [`read_cast`], a consumer of frames in the memory `accepts` says, asking for the
/// cursor's metadata if `cursor`, and looking for `colors` in every pixel.
pub(crate) fn read_cast_as(
    remote: PipeWireRemote,
    config: PathBuf,
    node: u32,
    (width, height): (u32, u32),
    (accepts, cursor): (Accepts, bool),
    length: Duration,
    colors: &[[u8; 3]],
) -> thread::JoinHandle<Read> {
    let colors = colors.to_vec();
    thread::spawn(move || {
        let pipewire =
            PipeWire::connect(&remote, &ClientConfig::File(config)).expect("the reader's PipeWire");
        let modifiers = match accepts {
            Accepts::Memfd | Accepts::Dmabuf => vec![LINEAR, I915_4_TILED],
            Accepts::LinearDmabuf => vec![LINEAR],
        };
        let offer = StreamOffer {
            width,
            height,
            sizes: None,
            max_fps: 60,
            formats: vec![FormatOffer {
                fourcc: XRGB8888,
                modifiers,
            }],
            cursor,
        };
        let dmabuf = accepts != Accepts::Memfd;
        let mut reader =
            Reader::new(&pipewire, "kokewm-e2e-reader", &offer, dmabuf).expect("a reader");
        reader.look_for(&colors);
        let placed = poll(TIMEOUT, Duration::from_millis(1), || {
            pipewire.dispatch().expect("a dispatch");
            reader.node()
        });
        assert!(placed.is_some(), "the reader's node is not placed");
        reader.link(node).expect("a link");
        let deadline = Deadline::after(length);
        let mut frames = Vec::new();
        let mut stalls = Vec::new();
        let mut looked = None;
        while !deadline.passed() && reader.ended().is_none() {
            #[expect(
                clippy::disallowed_methods,
                reason = "the reader's own stalls are real time; nothing is injected"
            )]
            let now = std::time::Instant::now();
            pipewire.dispatch().expect("a dispatch");
            let taken = reader.take_frames();
            if let Some(length) = looked.map(|before| now.duration_since(before))
                && length > STALL
            {
                stalls.push(Stall {
                    then: taken.first().and_then(|f| f.seq),
                    length,
                });
            }
            looked = Some(now);
            frames.extend(taken);
            thread::sleep(Duration::from_millis(1));
        }
        eprintln!("screencast: the reader took {:?}", reader.format());
        Read {
            frames,
            format: reader.format(),
            ended: reader.ended(),
            stalls,
        }
    })
}

/// The sequence numbers of the frames `read` took have no gap but those of the reader's own
/// stalls (the frames that came while it did not look, at most one for each [`STALL`] of it,
/// lost to PipeWire's latest frame; kokewm's frames are not): returns the count.
pub(crate) fn assert_no_gap(read: &Read) -> usize {
    let seqs: Vec<u64> = read
        .frames
        .iter()
        .map(|f| f.seq.expect("each frame has a header"))
        .collect();
    let gaps: Vec<_> = seqs.windows(2).filter(|w| w[1] != w[0] + 1).collect();
    let (stalled, gaps): (Vec<_>, Vec<_>) = gaps.into_iter().partition(|w| {
        let missed = w[1].saturating_sub(w[0] + 1);
        read.stalls.iter().any(|stall| {
            stall.then == Some(w[1])
                && u128::from(missed) <= stall.length.as_nanos().div_ceil(STALL.as_nanos())
        })
    });
    if !stalled.is_empty() {
        eprintln!(
            "screencast: {} gaps of the reader's stalls: {stalled:?} (stalls {:?})",
            stalled.len(),
            read.stalls
        );
    }
    assert!(
        gaps.is_empty(),
        "{} gaps: {gaps:?} (the reader's stalls: {:?})",
        gaps.len(),
        read.stalls
    );
    seqs.len()
}

/// Checks what every frame of a cast of a source of `size` (normal transform) read as
/// `read` tells (F2-7): times that rise, the normal transform, damage inside the frame (empty
/// only for a frame that shows nothing new: an idle resend; some frame's is not), a size
/// that fills a row-major buffer (a memfd's exactly); and where the frames were mapped
/// (`mapped`), that the source changed them (two distinct samples at least) and that their
/// damage covers every sampled pixel that changed since the frame before (a frame after a
/// gap of the reader's stalls is not compared: its damage is since a frame not read).
/// Returns how many frames were mapped.
pub(crate) fn assert_frames(read: &Read, (width, height): (u32, u32), mapped: bool) -> usize {
    let frames = &read.frames;
    let pts: Vec<i64> = frames
        .iter()
        .map(|f| f.pts_ns.expect("each frame has a header"))
        .collect();
    let falling: Vec<_> = pts.windows(2).filter(|w| w[0] >= w[1]).collect();
    assert!(falling.is_empty(), "times that do not rise: {falling:?}");
    for frame in frames {
        assert_eq!(frame.transform, Some(0), "the normal transform: {frame:?}");
        let damage = frame.damage.as_deref().expect("each frame has damage");
        assert!(
            damage.iter().all(|&(x, y, w, h)| x >= 0
                && y >= 0
                && w > 0
                && h > 0
                && x as u32 + w <= width
                && y as u32 + h <= height),
            "damage inside the frame: {frame:?}"
        );
    }
    assert!(
        frames
            .iter()
            .any(|f| f.damage.as_ref().is_some_and(|d| !d.is_empty())),
        "the frames tell what changed"
    );
    let bytes = width * 4 * height;
    let size = frames.first().map_or(0, |f| f.size);
    assert!(
        size >= bytes && frames.iter().all(|f| f.size == size),
        "each frame fills its buffer: {size} bytes, {bytes} at least"
    );
    if read.format.is_some_and(|f| f.memory == Memory::Memfd) {
        assert_eq!(size, bytes, "a memfd frame's rows are packed");
    }
    if !mapped {
        return 0;
    }
    assert!(
        frames.iter().all(|f| f.sample.is_some()),
        "the reader maps every frame"
    );
    let mut samples: Vec<u64> = frames.iter().filter_map(|f| f.sample).collect();
    samples.sort_unstable();
    samples.dedup();
    assert!(samples.len() >= 2, "the moving scene changes the frames");
    let changed: usize = frames.iter().filter_map(|f| f.changed).sum();
    assert!(changed > 0, "sampled pixels change from frame to frame");
    let after_its_frame_before = |pair: &[ReadFrame]| match (pair[0].seq, pair[1].seq) {
        (Some(before), Some(seq)) => seq == before + 1,
        _ => false,
    };
    let uncovered: Vec<(Option<u64>, usize)> = frames
        .windows(2)
        .filter(|pair| after_its_frame_before(pair))
        .filter_map(|pair| Some((pair[1].seq, pair[1].uncovered?)))
        .filter(|(_, n)| *n > 0)
        .collect();
    assert!(
        uncovered.is_empty(),
        "changed pixels outside the damage (seq, count): {uncovered:?}"
    );
    frames.len()
}

/// Streams the output `HEADLESS-1` of `outputs` for `length` to a reader taking each of
/// `kinds` (memory, and the cursor's metadata asked for: the cast's cursor-mode is then
/// metadata), each from its own session; expects at least `at_least` frames of each.
fn stream_cast(
    test: &str,
    outputs: &str,
    size: (u32, u32),
    length: Duration,
    at_least: usize,
    kinds: &[(Accepts, bool)],
) {
    let artifacts = Artifacts::new(test);
    let session = CastSession::start();
    let args = [
        "--backend",
        "headless",
        "--outputs",
        outputs,
        "--debug-invert-moving",
        "256,256",
        "--validation",
        "fatal",
        "--census-check",
    ];
    let launch = Launch {
        wire_log: false,
        commit_trace: false,
        watchdog: length * 2 + Duration::from_secs(300),
        ..Launch::default()
    };
    let mut kokewm = Kokewm::start(&session, &artifacts, &args, launch);
    let backend = Backend::connect(&session.address());
    for &(accepts, cursor) in kinds {
        let mode = if cursor {
            CURSOR_METADATA
        } else {
            CURSOR_EMBEDDED
        };
        let (path, node) = backend.cast("HEADLESS-1", mode);
        assert_eq!(census_count(&session, &kokewm, "screencast.casts"), 1);
        let read = read_cast_as(
            session.remote(),
            session.client_config(),
            node,
            size,
            (accepts, cursor),
            length,
            &[],
        )
        .join()
        .expect("the reader");
        assert!(read.ended.is_none(), "the reader ended: {:?}", read.ended);
        let mapped = accepts.mapped(read.format);
        let count = assert_no_gap(&read);
        let checked = assert_frames(&read, size, mapped);
        eprintln!(
            "screencast: {count} frames read as {accepts:?} ({checked} mapped), the cursor's \
             metadata {cursor}"
        );
        assert!(count >= at_least, "{count} frames, {at_least} at least");
        for frame in &read.frames {
            match &frame.cursor {
                // No pointer is on the headless output: the cursor is off the frames.
                Some(told) => {
                    assert!(cursor, "an embedded cursor has no metadata: {frame:?}");
                    assert_eq!(told.id, 0, "the cursor is off the output: {frame:?}");
                }
                None => assert!(!cursor, "a frame without the cursor's metadata: {frame:?}"),
            }
        }
        backend.stop(&path);
        let stopped = poll(TIMEOUT, POLL, || {
            (census_count(&session, &kokewm, "screencast.casts") == 0
                && census_count(&session, &kokewm, "screencast.buffers") == 0)
                .then_some(())
        });
        assert!(stopped.is_some(), "the cast let go of its stream");
    }
    drop(backend);
    kokewm.signal(Signal::SIGTERM);
    kokewm.expect_exit(0, EXIT_TIMEOUT);
    let failures = kokewm.exit_check_failures();
    assert!(failures.is_empty(), "failed exit checks: {failures:#?}");
    assert!(
        session
            .pipewire
            .devices()
            .expect("its descriptors")
            .is_empty()
    );
}

/// The smoke (m3-plan P5): a 60 Hz output's cast, three seconds as memfds, three as
/// dmabufs and three as LINEAR dmabufs whose consumer draws the cursor, every frame in
/// sequence, nearly every frame of the output (179 of 180 read; a sink that took every other
/// frame read 89), each frame's metadata and, where the reader maps them, its pixels.
#[test]
fn headless_mutter_screencast() {
    stream_cast(
        "headless_mutter_screencast",
        "1280x720@60",
        (1280, 720),
        Duration::from_secs(3),
        150,
        &[
            (Accepts::Memfd, false),
            (Accepts::Dmabuf, false),
            (Accepts::LinearDmabuf, true),
        ],
    );
}

/// The full tier (m3-plan P5): 4K at 60 Hz for ten minutes, no gap.
#[test]
#[ignore = "the full tier: ten minutes (scripts/check-gpu.sh --tier full)"]
fn headless_mutter_screencast_4k60() {
    stream_cast(
        "headless_mutter_screencast_4k60",
        "3840x2160@60",
        (3840, 2160),
        Duration::from_secs(600),
        60 * 600 * 9 / 10,
        &[(Accepts::Memfd, false)],
    );
}

/// A window's frame: its number in its first pixel (B, G, R), opaque.
pub(crate) fn stamp_of(n: u32) -> [u8; 4] {
    let [b, g, r, _] = n.to_le_bytes();
    [b, g, r, 255]
}

/// The smoke of a window's cast (CP-M3-2 F2-6; m3-plan P5 and C3): a minimized window
/// (no output shows it), cast through `RecordWindow` with the id `GetWindows` published,
/// streams frames of its size drawn from its offscreen, in sequence, showing each new frame
/// it draws (its number in its first pixel) at each frame callback, which the cast's clock
/// answers; the window going closes the session; kokewm exits cleanly.
#[test]
fn headless_mutter_window_screencast() {
    let artifacts = Artifacts::new("headless_mutter_window_screencast");
    let session = CastSession::start();
    let args = [
        "--backend",
        "headless",
        "--outputs",
        "640x480@60",
        "--validation",
        "fatal",
        "--census-check",
    ];
    let launch = Launch {
        wire_log: false,
        commit_trace: false,
        ..Launch::default()
    };
    let mut kokewm = Kokewm::start(&session, &artifacts, &args, launch);
    let mut app = kokewm.connect();
    let toplevel = app.create_toplevel().expect("a toplevel");
    let configured = poll(TIMEOUT, POLL, || {
        app.roundtrip_blocking().expect("the window's connection");
        app.is_configured(toplevel).then_some(())
    });
    assert!(configured.is_some(), "the window is not configured");
    let (width, height) = (64, 48);
    app.ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
        .expect("the window's buffer");
    app.set_minimized(toplevel).expect("the minimize request");
    let mut stamped = 0u32;
    app.stamp(toplevel, stamp_of(stamped)).expect("a frame");
    // Each frame callback draws the next frame (the first may come before the cast does).
    let mut done = app.frames_done(toplevel);
    app.roundtrip_blocking().expect("the window's connection");

    let backend = Backend::connect(&session.address());
    let listed = poll(TIMEOUT, POLL, || {
        let windows = backend.windows();
        (windows.len() == 1).then_some(windows)
    });
    let [window] = listed.expect("GetWindows lists the window")[..] else {
        panic!("one window");
    };
    let (path, node) = backend.cast_window(window);
    assert_eq!(census_count(&session, &kokewm, "screencast.casts"), 1);
    let size = (width.unsigned_abs(), height.unsigned_abs());
    let reader = read_cast(
        session.remote(),
        session.client_config(),
        node,
        size,
        false,
        Duration::from_secs(3),
    );
    while !reader.is_finished() {
        app.roundtrip_blocking().expect("the window's connection");
        if app.frames_done(toplevel) > done {
            done = app.frames_done(toplevel);
            stamped += 1;
            app.stamp(toplevel, stamp_of(stamped)).expect("a frame");
        }
        thread::sleep(Duration::from_millis(1));
    }
    let read = reader.join().expect("the reader");
    assert!(read.ended.is_none(), "the reader ended: {:?}", read.ended);
    let count = assert_no_gap(&read);
    let mapped = Accepts::Memfd.mapped(read.format);
    assert_frames(&read, size, mapped);
    eprintln!("screencast: {count} frames of the window read, {stamped} drawn");
    assert!(
        stamped >= 90,
        "the cast's clock answers the window: {stamped} frames drawn"
    );
    assert!(count >= 60, "{count} frames of the window");
    let shown: Vec<u32> = read
        .frames
        .iter()
        .filter_map(|f| f.first_pixel)
        .map(|p| u32::from_le_bytes([p[0], p[1], p[2], 0]))
        .collect();
    assert!(
        shown.windows(2).all(|w| w[0] <= w[1]) && shown.last() > shown.first(),
        "the frames show the window's new frames in order: {shown:?}"
    );

    let mut closed = backend.closed(&path);
    app.destroy_toplevel(toplevel).expect("the window goes");
    app.roundtrip_blocking().expect("the window's connection");
    assert!(closed.next().is_some(), "the session closed");
    let ended = poll(TIMEOUT, POLL, || {
        (census_count(&session, &kokewm, "screencast.casts") == 0).then_some(())
    });
    assert!(ended.is_some(), "the cast ended with its window");
    drop(backend);
    drop(app);
    kokewm.signal(Signal::SIGTERM);
    kokewm.expect_exit(0, EXIT_TIMEOUT);
    let failures = kokewm.exit_check_failures();
    assert!(failures.is_empty(), "failed exit checks: {failures:#?}");
}

/// The frames of `seqs`, read with `stalls`.
fn read_of(seqs: &[u64], stalls: Vec<Stall>) -> Read {
    let frames = seqs
        .iter()
        .map(|&seq| ReadFrame {
            seq: Some(seq),
            pts_ns: None,
            damage: None,
            transform: None,
            cursor: None,
            size: 0,
            first_pixel: None,
            sample: None,
            changed: None,
            uncovered: None,
            colors: Vec::new(),
            rewritten: false,
        })
        .collect();
    Read {
        frames,
        format: None,
        ended: None,
        stalls,
    }
}

/// A gap that the reader's own stall made (the frames that came while it did not look) is
/// let through; one without a stall before the frame after it fails.
#[test]
fn only_a_gap_of_the_readers_stall_is_let_through() {
    let stall = |then, ms| Stall {
        then: Some(then),
        length: Duration::from_millis(ms),
    };
    assert_eq!(
        assert_no_gap(&read_of(&[0, 1, 2, 5, 6], vec![stall(5, 50)])),
        5
    );
    let unexcused =
        std::panic::catch_unwind(|| assert_no_gap(&read_of(&[0, 1, 2, 5, 6], vec![stall(6, 50)])));
    assert!(unexcused.is_err(), "a stall before another frame");
    let longer =
        std::panic::catch_unwind(|| assert_no_gap(&read_of(&[0, 1, 2, 7, 8], vec![stall(7, 50)])));
    assert!(longer.is_err(), "more frames than the stall's length");
}
