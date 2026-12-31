// SPDX-License-Identifier: GPL-3.0-or-later
//! One combination of m5a-tables 5.2 in the TTY loop: its head on the fake KMS device with
//! every plane the fake has (the primary's, an overlay, the cursor's copied as Smithay copies
//! it), `outputs.toml` giving its scale, transform, HDR and VRR, a fullscreen window offering
//! the plane candidate, the lock, the cursor and the capture of the combination; what the
//! frames on screen showed; and the loss injected at the combination's point. M5b's rows
//! (m5b-plan 6.3) give the candidate the buffers and the colors of [`ColorSource`].

use std::time::Duration;

use koke_geom::Point;
use koke_time::Clock as _;
use smithay::backend::allocator::{Allocator as _, Fourcc, Modifier};
use smithay::reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::Kind as FeedbackKind;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;

use super::super::heads::{edid, small};
use super::super::{GLOBAL_LINGER, LIMITS, Session, chains_then, config, parts_on, since};
use crate::app::clock::MonotonicClock;
use crate::app::control::BackendControl as _;
use crate::app::ipc::IpcTarget as _;
use crate::app::nested::HostAllocator;
use crate::app::nested::host_allocator_on;
use crate::app::output_change::OutputChange;
use crate::app::profiles::{ModeSpec, OutputSettings};
use crate::app::recovery::RecoveryLimits;
use crate::app::scanout_holds::{HoldState, ScanoutPlane};
use crate::app::tty::heads::TtyHead;
use crate::app::tty::outputs::HeadFacts;
use crate::backend::tty::edid::vrr::{VrrRange, VrrRangeSource};
use crate::input::{InputEvent, OutputId};
use crate::output::configure::{HeadId, Power};
use crate::output::drm::{ScanoutChain as _, ScanoutDepth};
use crate::output::{CursorOutcome, NotTakenAt, PlaneFlags, RenderingFallback};
use crate::testkit::client::{
    BufferState, ClientBuffer, ClientCapture, ClientColorManager, ClientImageDescription,
    ClientLockSurface, ClientSubsurface, ClientSurface, ClientToplevel, DmabufCreate, DmabufSpec,
    DmabufSpecPlane, FeedbackEvent, ParamsRequest, ShmContents, TestClient,
};
use crate::testkit::combinations::{
    Color, Combination, CursorSource, Head, Look, LossPoint, Offer, PlaneFault, Riding, Source,
    Turn, Vrr,
};
use crate::testkit::fake_cursor::FakeCursorTheme;
use crate::testkit::fake_scanout::{FakePlanes, FakeScanout, PlaneRefusal, QueuedPlanes};
use crate::testkit::fake_tty::{dp2_connector, dp4_connector, hdmi_a2_connector, mode_facts};
use crate::testkit::tty_journal::{DeviceState, TtyEntry, TtyJournal};

/// Any number of losses, 10 s for the first flip of a new device.
const MANY_LOSSES: RecoveryLimits = RecoveryLimits {
    window: Duration::from_secs(60),
    losses: u32::MAX,
    first_flip: Duration::from_secs(10),
};

/// What the fake CRTC of every combination's head can take: the primary plane, one overlay
/// plane and the cursor plane (m5a-tables 5.2: the fake's power table, ADR-028 decision 7).
const PLANES: FakePlanes = FakePlanes {
    primary: true,
    overlays: 1,
    cursor: true,
};

/// The largest cursor the fake's cursor plane takes, copied as Smithay copies it (A770's).
const CURSOR_PLANE: i32 = 256;

/// The theme cursor's size in logical pixels.
const THEME_SIZE: u32 = 24;

/// A client cursor's buffer, in pixels at scale 1.
const CLIENT_CURSOR: i32 = 32;

/// Where the video's subsurface shows in its window, and its buffers' size.
const VIDEO_AT: (i32, i32) = (16, 16);
const VIDEO_SIZE: (i32, i32) = (64, 48);

/// How many video frames make the subsurface a video (20 in the last second, and some).
const VIDEO_BURST: usize = 24;

/// Where the pointer rests: away from the video, inside every output's logical size.
const POINTER: (f64, f64) = (150.0, 150.0);

/// The refresh of each head's second mode, which a configuration before the loss switches to
/// (below 60 Hz: `config.toml`'s rules keep HDR at 60 Hz at most).
const OTHER_REFRESH_MHZ: u32 = 50_000;

/// The buffer and the color of the fullscreen candidate (m5b-plan 6.3's surfaces): M5a's
/// untagged 8-bit RGB, or a color-managed one or another format (each a LINEAR dmabuf of the
/// GPU's; the YCbCr ones exported and filled by the device, as a video decoder fills them).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum ColorSource {
    /// XRGB8888, untagged: M5a's.
    Untagged,
    /// XRGB2101010 of PQ on BT.2020 with the output's luminances (0, 10000, 203 cd/m²).
    PqAsOutput,
    /// The same with other luminances (a reference of 100 cd/m²).
    PqOther,
    /// ABGR16161616F of Windows-scRGB.
    ScRgb,
    /// NV12, untagged.
    Nv12,
    /// P010 of PQ on BT.2020.
    P010,
    /// XRGB2101010, untagged.
    Rgb10Sdr,
}

/// What the frames of a head showed, as the fake chain took them, and what the head held and
/// ran at once the head settled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Shown {
    /// The primary plane scanned a client buffer out.
    pub(super) primary: bool,
    /// How many client buffers overlay planes scanned out.
    pub(super) overlays: usize,
    /// The cursor plane showed the cursor.
    pub(super) cursor_plane: bool,
    /// How many times the renderer drew the cursor's element (into its C0 tile) in the
    /// frame: once when the cursor is composited, never when it is on its plane or hidden.
    pub(super) cursor_tiles: usize,
    /// The buffers the head holds on screen.
    pub(super) holds: usize,
    /// The CRTC's VRR_ENABLED.
    pub(super) vrr: bool,
}

impl Shown {
    /// What m5a-tables 1.2, 1.3 and 2.1 let the planes take for `c` once its head settled
    /// (the fake's planes take whatever the flags let them): a client buffer goes to the
    /// primary or an overlay plane only without a capture, the lock, an HDR or 10-bit encode,
    /// a framebuffer effect, a window effect or a source that is not 8-bit RGB; the cursor to
    /// its plane unless it is hidden, embedded in a capture, on an HDR output or a turned one,
    /// or scaled; a composited cursor in front of the fullscreen candidate keeps it off the
    /// primary plane. VRR runs while it is wanted and the lock does not forbid it.
    pub(super) fn expected(c: &Combination) -> Self {
        let plain = c.riding == Riding::None
            && !c.locked
            && c.color == Color::Sdr8
            && !c.invert
            && c.look == Look::Identity
            && c.source == Source::Rgb8;
        let cursor_shows = c.cursor != CursorSource::Hidden;
        let cursor_plane = cursor_shows
            && c.riding != Riding::Embedded
            && c.color != Color::Hdr
            && c.turn == Turn::Normal
            && c.cursor != CursorSource::ClientScaled;
        let primary = c.offer == Offer::Fullscreen && plain && (!cursor_shows || cursor_plane);
        let overlays = usize::from(c.offer == Offer::Video && plain);
        Self {
            primary,
            overlays,
            cursor_plane,
            cursor_tiles: usize::from(cursor_shows && !cursor_plane),
            holds: usize::from(primary) + overlays,
            vrr: c.vrr == Vrr::Throttled && !c.locked,
        }
    }
}

/// The fake KMS device's connector, head and output of a combination's head.
struct HeadOf {
    kind: Head,
    head: HeadId,
    /// Where it starts as a second head: the logical width of the first.
    position_x: i32,
    facts: HeadFacts,
    /// Its connector's name in `outputs.toml`.
    name: &'static str,
    /// Its mode, the first of its two.
    mode: (u16, u16),
}

impl HeadOf {
    /// DP-2 600x360 with its masked EDID (its monitor and HDR sink), vrr_capable with
    /// 48-160 Hz; DP-4 320x240, not vrr_capable; HDMI-A-2 320x240, without the property.
    /// Each lists its mode at 60 Hz (preferred) and at 50 Hz.
    fn of(head: Head) -> Self {
        let (connector, name, mode) = match head {
            Head::Dp2 => (dp2_connector(), "DP-2", (600, 360)),
            Head::Dp4 => (dp4_connector(), "DP-4", (320, 240)),
            Head::HdmiA2 => (hdmi_a2_connector(), "HDMI-A-2", (320, 240)),
        };
        let mut connector = small(connector, mode.0, mode.1);
        connector
            .modes
            .push(mode_facts(mode.0, mode.1, OTHER_REFRESH_MHZ, false));
        let id = HeadId(connector.id);
        let facts = match head {
            Head::Dp2 => {
                let mut facts =
                    HeadFacts::read(connector, Some(&edid("DP-2"))).with_vrr_capable(Some(true));
                facts.vrr_range = Ok(Some(VrrRange {
                    min_hz: 48,
                    max_hz: 160,
                    source: VrrRangeSource::Edid14Range,
                }));
                facts
            }
            Head::Dp4 => HeadFacts::read(connector, None).with_vrr_capable(Some(false)),
            Head::HdmiA2 => HeadFacts::read(connector, None),
        };
        Self {
            kind: head,
            head: id,
            position_x: 0,
            facts,
            name,
            mode,
        }
    }
}

/// `outputs.toml` for `c`'s head: DP-2 at 1.5, the others at 1; the combination's transform,
/// HDR, and VRR (`always` while throttled, `off` otherwise, on a head that can); a second
/// head, if any, to its right, as it starts.
fn outputs_toml(c: &Combination, name: &str, second: Option<&HeadOf>) -> String {
    let scale = |head: Head| if head == Head::Dp2 { "1.5" } else { "1" };
    let second = second.map_or_else(String::new, |of| {
        format!(
            "[[output]]\nmatch = {{ connector = \"{}\" }}\nscale = {}\nposition = [{}, 0]\n",
            of.name,
            scale(of.kind),
            of.position_x,
        )
    });
    let scale = scale(c.head);
    let transform = match c.turn {
        Turn::Normal => "normal",
        Turn::Quarter => "90",
    };
    let hdr = c.color == Color::Hdr;
    let vrr = match c.vrr {
        Vrr::Throttled => "always",
        Vrr::Off | Vrr::Incapable => "off",
    };
    format!(
        "[[output]]\nmatch = {{ connector = \"{name}\" }}\nscale = {scale}\n\
         position = [0, 0]\ntransform = \"{transform}\"\nhdr = {hdr}\nvrr = \"{vrr}\"\n\
         {second}"
    )
}

/// A combination's session and its clients.
pub(super) struct Run {
    pub(super) s: Session,
    pub(super) c: Combination,
    /// Whether the loss is injected (else the run is the same without it).
    lose: bool,
    /// The combination's head.
    head: HeadId,
    /// The second head, of a combination of two.
    pub(super) second: Option<HeadId>,
    output: OutputId,
    output_name: String,
    window: TestClient,
    toplevel: ClientToplevel,
    video: Option<ClientSubsurface>,
    locker: Option<(TestClient, ClientLockSurface)>,
    grim: Option<(TestClient, ClientCapture)>,
    /// The size of the head's first mode.
    mode: (u16, u16),
    /// What the loss phase saw (with a loss).
    pub(super) loss: LossSeen,
    /// The window's configured size when its head was unplugged.
    unplugged_size: Option<(i32, i32)>,
    config_dir: tempfile::TempDir,
    /// The candidate's buffers and color (M5a's: untagged 8-bit RGB).
    color: ColorSource,
    /// The window's color manager, once a row sets a color.
    color_manager: Option<ClientColorManager>,
    /// The YCbCr buffers the device exported for the candidate, kept until the run ends.
    exports: Vec<koke_gpu::ExportedDmabuf>,
}

/// What the run saw of its loss.
#[derive(Debug, Default)]
pub(super) struct LossSeen {
    /// The loss was injected.
    injected: bool,
    /// The buffers held just before the loss.
    pub(super) held_before: Vec<(ScanoutPlane, WlBuffer)>,
    /// The buffers held once the device was rebuilt, before any frame of the new device
    /// flipped.
    pub(super) held_at_rebuild: Option<Vec<(ScanoutPlane, WlBuffer)>>,
    /// How many frames the head's chain had queued when the loss was injected: the frames
    /// after them are the new device's (a lost device queues none).
    queued_at_inject: usize,
    /// What the planes of the first frame queued after the rebuild showed.
    pub(super) first_after: Option<QueuedPlanes>,
    /// The same of the second head, if any.
    queued_at_inject_second: usize,
    pub(super) second_first_after: Option<QueuedPlanes>,
}

/// A dmabuf of `fourcc` and `(w, h)` from the render node `node` with `modifier`, created by
/// `client`.
fn dmabuf_of(
    client: &mut TestClient,
    node: koke_gpu::DrmNodeId,
    fourcc: Fourcc,
    modifier: Modifier,
    size: (i32, i32),
) -> ClientBuffer {
    dmabuf_created(
        client,
        node,
        fourcc,
        modifier,
        size,
        DmabufCreate::Immediate,
    )
}

/// [`dmabuf_of`], created `how`.
fn dmabuf_created(
    client: &mut TestClient,
    node: koke_gpu::DrmNodeId,
    fourcc: Fourcc,
    modifier: Modifier,
    (w, h): (i32, i32),
    how: DmabufCreate,
) -> ClientBuffer {
    use smithay::backend::allocator::Buffer as _;
    let mut allocator = host_allocator_on(node).expect("an allocator");
    let mut allocate = |code| {
        allocator.create_buffer(
            u32::try_from(w).expect("a width"),
            u32::try_from(h).expect("a height"),
            code,
            &[modifier],
        )
    };
    // NVIDIA GBM may require AR30 storage. Keep the requested XR30
    // interpretation for the client, which ignores the two alpha bits.
    let dmabuf = match allocate(fourcc) {
        Err(_) if fourcc == Fourcc::Xrgb2101010 => allocate(Fourcc::Argb2101010),
        result => result,
    }
    .expect("a dmabuf");
    let chosen = dmabuf.format().modifier;
    let fd = dmabuf
        .handles()
        .next()
        .expect("a plane")
        .try_clone_to_owned()
        .expect("the plane's fd");
    let spec = DmabufSpec {
        width: w,
        height: h,
        fourcc: fourcc as u32,
        modifier: u64::from(chosen),
        planes: vec![DmabufSpecPlane {
            fd,
            offset: dmabuf.offsets().next().expect("an offset"),
            stride: dmabuf.strides().next().expect("a stride"),
        }],
    };
    client
        .create_dmabuf_with(spec, how)
        .expect("a dmabuf buffer")
}

impl Run {
    /// The combination's head driven as it asks (with `second`, a second head to its right,
    /// at scale 1.5 for DP-2 and 1 for the others, in its first mode, untransformed), its
    /// first frames flipped, the journal emptied, and every client in place: the window and
    /// its candidate, the lock, the cursor, the capture; settled.
    pub(super) fn start_with(c: &Combination, lose: bool, second: Option<Head>) -> Self {
        let of = HeadOf::of(c.head);
        let second = second.map(|kind| {
            let mut second = HeadOf::of(kind);
            let scale = if c.head == Head::Dp2 { 1.5 } else { 1.0 };
            second.position_x = (f64::from(of.mode.0) / scale) as i32;
            second
        });
        // In memory: a screenshot is synced into it, which takes seconds on a busy disk.
        let dir = tempfile::tempdir_in("/dev/shm").expect("a directory");
        std::fs::write(
            dir.path().join("outputs.toml"),
            outputs_toml(c, of.name, second.as_ref()),
        )
        .expect("written");
        let dir_arg = dir.path().to_str().expect("a UTF-8 path").to_owned();
        let mut args = vec!["--config-dir", dir_arg.as_str()];
        if c.invert {
            args.extend(["--debug-invert", "0,0,40,30"]);
        }
        let mut cfg = config(&args);
        cfg.recovery.limits = MANY_LOSSES;
        let journal = TtyJournal::new();
        let heads = std::iter::once(of.facts.clone())
            .chain(second.as_ref().map(|s| s.facts.clone()))
            .collect();
        let (mut parts, validation) = parts_on(&cfg, LIMITS, &journal, DeviceState::new(), heads);
        parts.chains = chains_then(parts.chains, |_, mut chain| {
            chain.set_planes(PLANES);
            chain.copy_cursor_like_smithay((CURSOR_PLANE, CURSOR_PLANE).into());
            Ok(chain)
        });
        let mut s = Session::from_parts(&cfg, parts, journal, validation);
        let vrr_capable = |head: Head| match head {
            Head::Dp2 => Some(true),
            Head::Dp4 => Some(false),
            Head::HdmiA2 => None,
        };
        s.app.kms.set_vrr_capable(of.head.0, vrr_capable(c.head));
        if let Some(second) = &second {
            s.app
                .kms
                .set_vrr_capable(second.head.0, vrr_capable(second.kind));
        }
        s.until_no_flip_pending("the first frames are flipped");
        s.app
            .runtime
            .state_mut()
            .use_cursor_images(Box::new(FakeCursorTheme::with(&["default"])), THEME_SIZE);
        let (output, output_name) = {
            let h = s.app.heads.get_mut(of.head).expect("the head");
            (h.id, h.name.clone())
        };
        let mut window = s.connect();
        let toplevel = window.create_toplevel().expect("a toplevel");
        window.set_fullscreen(toplevel).expect("fullscreen");
        let mut run = Self {
            s,
            c: *c,
            lose,
            head: of.head,
            second: second.map(|s| s.head),
            output,
            output_name,
            window,
            toplevel,
            video: None,
            locker: None,
            grim: None,
            mode: of.mode,
            loss: LossSeen::default(),
            unplugged_size: None,
            config_dir: dir,
            color: ColorSource::Untagged,
            color_manager: None,
            exports: Vec::new(),
        };
        run.map();
        run.lock();
        run.place_cursor();
        run.capture();
        run.settle();
        run.s.journal.take();
        run
    }

    /// One loop iteration with every client: each flushes, the loop runs (the window's
    /// client reads with it), then the others read.
    pub(super) fn iterate(&mut self) {
        for client in self.others() {
            client.flush().expect("a client flushes");
        }
        self.s.iterate(Some(&mut self.window));
        self.note_rebuild();
        for client in self.others() {
            client.read_and_dispatch().expect("a client reads");
        }
    }

    /// With the loss injected, notes what the head holds once the device is rebuilt: at the
    /// end of the iteration that rebuilt it (its new frames are queued, none flipped yet).
    fn note_rebuild(&mut self) {
        if self.lose
            && self.loss.injected
            && self.loss.held_at_rebuild.is_none()
            && self.s.app.recovery.rebuilds() >= 1
        {
            self.loss.held_at_rebuild = Some(self.held_if_driven());
        }
    }

    /// The clients besides the window's.
    fn others(&mut self) -> Vec<&mut TestClient> {
        self.locker
            .iter_mut()
            .map(|(c, _)| c)
            .chain(self.grim.iter_mut().map(|(c, _)| c))
            .collect()
    }

    /// Iterates until `done` holds (at most 10 s).
    pub(super) fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let start = MonotonicClock.now();
        for _ in 0..5_000 {
            if done(self) {
                return;
            }
            assert!(
                since(start) < Duration::from_secs(10),
                "{}: {what}: not within 10 s",
                self.c.id
            );
            self.iterate();
        }
        panic!("{}: {what}: not within 5000 iterations", self.c.id);
    }

    /// Iterates for `d` at least.
    fn run_for(&mut self, d: Duration) {
        let start = MonotonicClock.now();
        self.until("time passes", |_| since(start) >= d);
    }

    /// The combination's head.
    fn h(&mut self) -> &mut TtyHead<FakeScanout<HostAllocator>> {
        self.s.app.heads.get_mut(self.head).expect("the head")
    }

    /// The fake chain of `head`.
    pub(super) fn chain_of(&mut self, head: HeadId) -> &mut FakeScanout<HostAllocator> {
        self.s
            .app
            .heads
            .get_mut(head)
            .expect("the head")
            .output
            .presenter_mut()
            .chain_mut()
            .inner_mut()
    }

    /// Whether a head has a flip pending.
    fn flip_pending(&mut self) -> bool {
        self.s.app.heads.ids().into_iter().any(|head| {
            self.s
                .app
                .heads
                .get_mut(head)
                .is_some_and(|h| h.output.presenter_mut().flip_pending())
        })
    }

    /// Whether a head's clock has something to draw.
    fn has_work(&mut self) -> bool {
        self.s.app.heads.ids().into_iter().any(|head| {
            self.s
                .app
                .heads
                .get(head)
                .is_some_and(|h| h.clock.has_work())
        })
    }

    /// Iterates until the head has no flip pending and nothing left to draw, after two
    /// iterations at least (what came since the last one, an input or a commit, asks for its
    /// frame in the next).
    pub(super) fn settle(&mut self) {
        for _ in 0..2 {
            self.iterate();
        }
        self.until("the heads are idle", |r| !r.flip_pending() && !r.has_work());
    }

    /// A LINEAR dmabuf of `fourcc` and `(w, h)` from the GPU's render node, of the window's
    /// client.
    fn dmabuf(&mut self, fourcc: Fourcc, size: (i32, i32)) -> ClientBuffer {
        let gpu = self.s.app.runtime.renderer_mut().gpu();
        let node = gpu.info().render_node;
        let modifier = Modifier::from(
            koke_gpu::testing::render_modifier(
                gpu,
                crate::vk_smithay::formats::fourcc_to_gpu(fourcc),
            )
            .0,
        );
        dmabuf_of(&mut self.window, node, fourcc, modifier, size)
    }

    /// The window's configured size.
    fn window_size(&self) -> (i32, i32) {
        self.window
            .last_configure(self.toplevel)
            .map(|c| c.size)
            .filter(|&(w, h)| w > 0 && h > 0)
            .unwrap_or((i32::from(self.mode.0), i32::from(self.mode.1)))
    }

    /// The window, fullscreen: an opaque shm buffer of its size without a candidate; the
    /// primary plane's candidate; or a dmabuf with alpha (no candidate) under a video's
    /// subsurface (the overlay's candidate). Under an effect, it shows at half opacity.
    fn map(&mut self) {
        let toplevel = self.toplevel;
        self.until("the toplevel is configured fullscreen", |r| {
            r.window
                .last_configure(toplevel)
                .is_some_and(|c| c.fullscreen)
        });
        match self.c.offer {
            Offer::None => {
                let white = self.white();
                self.window
                    .ack_configure_and_attach_shm(toplevel, white)
                    .expect("the window's buffer");
            }
            Offer::Fullscreen => self.attach_candidate(true),
            Offer::Video => {
                let root = self.dmabuf(Fourcc::Argb8888, self.window_size());
                self.window
                    .ack_configure_and_attach_buffer(toplevel, root)
                    .expect("the window's buffer");
                let video = self
                    .window
                    .create_subsurface(toplevel, VIDEO_AT)
                    .expect("a subsurface");
                self.window.commit(toplevel).expect("the parent's commit");
                self.video = Some(video);
                self.feed_video(VIDEO_BURST);
            }
        }
        self.until("the window maps", |r| {
            r.s.app.runtime.state().windows().iter().next().is_some()
        });
        if self.c.look == Look::Effect {
            let state = self.s.app.runtime.state_mut();
            let id = state
                .windows()
                .iter()
                .map(|(id, _)| id)
                .next()
                .expect("the window");
            state.fx_mut().set_opacity(id, 0.5);
            self.commit_content();
        }
        self.settle();
    }

    /// Opaque white of the window's size.
    fn white(&self) -> ShmContents {
        let (width, height) = self.window_size();
        ShmContents::White { width, height }
    }

    /// A new buffer of the fullscreen candidate, after acknowledging the latest configure
    /// if `ack`: an XRGB8888 dmabuf of the window's size for an 8-bit RGB source. kokeWM
    /// takes no client dmabuf of another format (a 10-bit or YUV one is a protocol error:
    /// `vk_smithay::formats`), so a source that is not 8-bit RGB is a buffer no plane can
    /// take in its stead, an shm one.
    fn attach_candidate(&mut self, ack: bool) {
        let toplevel = self.toplevel;
        match self.c.source {
            Source::Rgb8 => {
                let buffer = self.color_buffer();
                if ack {
                    self.window
                        .ack_configure_and_attach_buffer(toplevel, buffer)
                        .expect("the window's buffer");
                } else {
                    self.window
                        .attach_buffer(toplevel, buffer)
                        .expect("a buffer commit");
                }
            }
            Source::Other => {
                let white = self.white();
                if ack {
                    self.window
                        .ack_configure_and_attach_shm(toplevel, white)
                        .expect("the window's buffer");
                } else {
                    self.window
                        .attach_shm(toplevel, white)
                        .expect("a buffer commit");
                }
            }
        }
    }

    /// A new buffer of the candidate's [`ColorSource`], of the window's size.
    fn color_buffer(&mut self) -> ClientBuffer {
        let size = self.window_size();
        let ycbcr = |fourcc| match fourcc {
            Fourcc::P010 => koke_color::ycbcr::CodeDepth::Bits10,
            _ => koke_color::ycbcr::CodeDepth::Bits8,
        };
        let fourcc = match self.color {
            ColorSource::Untagged => Fourcc::Xrgb8888,
            ColorSource::PqAsOutput | ColorSource::PqOther | ColorSource::Rgb10Sdr => {
                Fourcc::Xrgb2101010
            }
            ColorSource::ScRgb => Fourcc::Abgr16161616f,
            ColorSource::Nv12 => Fourcc::Nv12,
            ColorSource::P010 => Fourcc::P010,
        };
        if !matches!(fourcc, Fourcc::Nv12 | Fourcc::P010) {
            return self.dmabuf(fourcc, size);
        }
        let depth = ycbcr(fourcc);
        let top: u16 = match depth {
            koke_color::ycbcr::CodeDepth::Bits8 => 235,
            koke_color::ycbcr::CodeDepth::Bits10 => 940,
        };
        let side = |v: i32| u32::try_from(v).expect("a side");
        let picture = koke_render::reference::YcbcrPicture::from_fn(
            (side(size.0), side(size.1)),
            depth,
            move |x, _| if x % 2 == 0 { top } else { top / 2 },
            move |_, _| [top / 2 + 8, top / 2 + 8],
        )
        .expect("a YCbCr picture");
        let export = crate::vk_smithay::testing::export_ycbcr(
            self.s.app.runtime.renderer_mut().gpu(),
            fourcc,
            Modifier::Linear,
            &picture,
        );
        let spec = DmabufSpec {
            width: size.0,
            height: size.1,
            fourcc: fourcc as u32,
            modifier: u64::from(Modifier::Linear),
            planes: export
                .planes()
                .iter()
                .map(|p| DmabufSpecPlane {
                    fd: p.fd.try_clone_to_owned().expect("dup a plane fd"),
                    offset: p.offset,
                    stride: p.stride,
                })
                .collect(),
        };
        self.exports.push(export);
        self.window
            .create_dmabuf_with(spec, DmabufCreate::Immediate)
            .expect("a YCbCr dmabuf")
    }

    /// The window's color manager, bound once.
    fn color_manager(&mut self) -> ClientColorManager {
        if let Some(manager) = self.color_manager {
            return manager;
        }
        let manager = self.window.bind_color_manager(2).expect("a color manager");
        self.settle();
        self.color_manager = Some(manager);
        manager
    }

    /// A parametric description of `requests` made with the window's color manager.
    fn described(&mut self, requests: &[ParamsRequest]) -> ClientImageDescription {
        let manager = self.color_manager();
        let creator = self.window.create_params(manager).expect("a creator");
        for &request in requests {
            self.window.params(creator, request).expect("a request");
        }
        self.window
            .create_from_params(creator)
            .expect("a description")
    }

    /// PQ on BT.2020 with the luminances `[min × 10000, max, reference]`.
    fn pq(&mut self, luminances: [u32; 3]) -> ClientImageDescription {
        use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
            Primaries, TransferFunction,
        };
        self.described(&[
            ParamsRequest::TfNamed(TransferFunction::St2084Pq.into()),
            ParamsRequest::PrimariesNamed(Primaries::Bt2020.into()),
            ParamsRequest::Luminances(luminances),
        ])
    }

    /// The candidate's buffers and color from now on (m5b-plan 6.3): its description set on
    /// the window's surface, if it has one, with its next buffer.
    pub(super) fn set_color_source(&mut self, color: ColorSource) {
        self.color = color;
        let description = match color {
            ColorSource::Untagged | ColorSource::Nv12 | ColorSource::Rgb10Sdr => None,
            ColorSource::PqAsOutput | ColorSource::P010 => Some(self.pq([0, 10_000, 203])),
            ColorSource::PqOther => Some(self.pq([50, 10_000, 100])),
            ColorSource::ScRgb => {
                let manager = self.color_manager();
                Some(
                    self.window
                        .create_windows_scrgb(manager)
                        .expect("an scRGB description"),
                )
            }
        };
        if let Some(description) = description {
            let manager = self.color_manager();
            let toplevel = self.toplevel;
            self.window
                .set_image_description(manager, toplevel, description)
                .expect("the window's description");
        }
        self.commit_content();
        self.settle();
    }

    /// The client's cursor surface of a client-cursor row described as PQ on BT.2020 (a
    /// cursor that manages its color, ADR-029 decision 27), committed.
    pub(super) fn set_cursor_color_pq(&mut self) {
        let manager = self.color_manager();
        let description = self.pq([0, 10_000, 203]);
        self.window
            .set_image_description(manager, ClientSurface::Cursor, description)
            .expect("the cursor's description");
        self.window
            .commit_cursor_surface()
            .expect("the cursor's commit");
        self.settle();
    }

    /// `n` new frames of the video, one commit each: XRGB8888 dmabufs for an 8-bit RGB
    /// source, shm buffers for another (see [`Self::attach_candidate`]).
    fn feed_video(&mut self, n: usize) {
        let Some(video) = self.video else {
            return;
        };
        for _ in 0..n {
            match self.c.source {
                Source::Rgb8 => {
                    let frame = self.dmabuf(Fourcc::Xrgb8888, VIDEO_SIZE);
                    self.window
                        .attach_subsurface_buffer(video, frame)
                        .expect("a video frame");
                }
                Source::Other => self
                    .window
                    .attach_subsurface_shm(
                        video,
                        ShmContents::White {
                            width: VIDEO_SIZE.0,
                            height: VIDEO_SIZE.1,
                        },
                    )
                    .expect("a video frame"),
            }
        }
    }

    /// A new buffer of the candidate (or of the window without one), which the next frame
    /// shows: the video's frames keep coming at its rate.
    pub(super) fn commit_content(&mut self) {
        match self.c.offer {
            Offer::None => {
                let white = self.white();
                self.window
                    .attach_shm(self.toplevel, white)
                    .expect("a buffer commit");
            }
            Offer::Fullscreen => self.attach_candidate(false),
            Offer::Video => self.feed_video(VIDEO_BURST),
        }
    }

    /// The candidate's surface: the video's subsurface, or the window's.
    fn candidate_surface(&self) -> ClientSurface {
        match self.video {
            Some(video) => video.into(),
            None => self.toplevel.into(),
        }
    }

    /// The lock of a locked combination: a lock client's surface on the head, its frame
    /// flipped, the session locked.
    fn lock(&mut self) {
        if !self.c.locked {
            return;
        }
        let mut locker = self.s.connect();
        locker.lock_session().expect("a lock");
        let surface = locker
            .lock_surface(&self.output_name)
            .expect("a lock surface");
        self.locker = Some((locker, surface));
        self.until("the lock surface is configured", |r| {
            let (locker, surface) = r.locker.as_ref().expect("the locker");
            !locker.lock_surface_sizes(*surface).is_empty()
        });
        let (locker, surface) = self.locker.as_mut().expect("the locker");
        locker
            .ack_lock_surface_and_attach(*surface)
            .expect("the lock surface's buffer");
        self.until("the session is locked", |r| {
            r.locker.as_ref().is_some_and(|(l, _)| l.is_locked())
        });
    }

    /// The pointer on the head, and the cursor the combination asks for, set by the client
    /// whose surface the pointer is over (the lock's while locked): the theme's (the client
    /// sets none), a surface of the client's shown at one buffer pixel to one physical pixel
    /// or larger, or none.
    fn place_cursor(&mut self) {
        let output = self.output;
        self.s.app.on_input(InputEvent::PointerMotionAbsolute {
            output,
            at: Point::new(POINTER.0, POINTER.1),
            time_us: 1_000,
        });
        let scale_15 = self.c.head == Head::Dp2;
        let cursor = self.c.cursor;
        if cursor == CursorSource::Theme {
            self.settle();
            return;
        }
        self.until("the pointer entered the client", |r| {
            r.cursor_client().pointer_enter_serial().is_ok()
        });
        let client = self.cursor_client();
        match cursor {
            CursorSource::Theme => {}
            CursorSource::Hidden => client.hide_cursor().expect("hidden"),
            CursorSource::ClientUnscaled | CursorSource::ClientScaled => {
                // One buffer pixel to one physical pixel: 48 pixels shown at 32 logical ones
                // at 1.5, 32 at 32 at 1. Larger: 32 pixels at 32 logical ones at 1.5 (48
                // physical), at 64 at 1.
                let (pixels, shown) = match (cursor, scale_15) {
                    (CursorSource::ClientUnscaled, true) => (48, Some(CLIENT_CURSOR)),
                    (CursorSource::ClientUnscaled, false) => (CLIENT_CURSOR, None),
                    (_, true) => (CLIENT_CURSOR, Some(CLIENT_CURSOR)),
                    (_, false) => (CLIENT_CURSOR, Some(2 * CLIENT_CURSOR)),
                };
                client
                    .set_cursor_surface((pixels, pixels), (0, 0))
                    .expect("a cursor surface");
                if let Some(side) = shown {
                    client
                        .set_viewport(ClientSurface::Cursor, None, Some((side, side)))
                        .expect("a viewport");
                    client.commit_cursor_surface().expect("committed");
                }
            }
        }
        self.settle();
    }

    /// The client whose surface the pointer is over.
    fn cursor_client(&mut self) -> &mut TestClient {
        match &mut self.locker {
            Some((locker, _)) => locker,
            None => &mut self.window,
        }
    }

    /// The capture of the combination: an image-copy session of the head's output, with the
    /// cursor painted in or not.
    fn capture(&mut self) {
        match self.c.riding {
            Riding::None => {}
            Riding::NoCursor => self.start_capture(false),
            Riding::Embedded => self.start_capture(true),
        }
    }

    /// An image-copy session of the head's output starts, with the cursor painted in if
    /// `embedded`, and is told its buffers.
    pub(super) fn start_capture(&mut self, embedded: bool) {
        let mut grim = self.s.connect();
        let session = grim
            .capture_output(&self.output_name, embedded)
            .expect("a capture session");
        self.grim = Some((grim, session));
        self.until("the session is told its buffers", |r| {
            let (grim, session) = r.grim.as_ref().expect("the capture");
            grim.capture_constraints(*session)
                .is_some_and(|k| k.dones > 0)
        });
    }

    /// The capture session ends.
    pub(super) fn stop_capture(&mut self) {
        let (mut grim, session) = self.grim.take().expect("a capture");
        grim.destroy_capture(session);
        grim.flush().expect("flushed");
        let output = self.output;
        self.until("the session is gone", |r| {
            r.s.app.runtime.state().capture_on_output(output)
                == crate::output::planes::Capture::None
        });
        drop(grim);
    }

    /// A mode change made the head's output anew (a new output and wl_output global, of the
    /// same name): once the old global is gone, the combination's clients follow it as real
    /// ones do: the lock client locks the new output with a surface of its own, the cursor
    /// is set again at the pointer's enter, and a capture of the old output, which stopped,
    /// is made again of the new one.
    fn follow_the_new_output(&mut self) {
        self.run_for(GLOBAL_LINGER + Duration::from_millis(100));
        self.output = self.h().id;
        if let Some((mut locker, _)) = self.locker.take() {
            let surface = locker
                .lock_surface(&self.output_name)
                .expect("a lock surface");
            self.locker = Some((locker, surface));
            self.until("the new lock surface is configured", |r| {
                let (locker, surface) = r.locker.as_ref().expect("the locker");
                !locker.lock_surface_sizes(*surface).is_empty()
            });
            let (locker, surface) = self.locker.as_mut().expect("the locker");
            locker
                .ack_lock_surface_and_attach(*surface)
                .expect("the lock surface's buffer");
        }
        self.place_cursor();
        if let Some((mut grim, session)) = self.grim.take() {
            assert!(
                grim.capture_stopped(session),
                "{}: the old output's capture",
                self.c.id
            );
            grim.destroy_capture(session);
            drop(grim);
            self.capture();
        }
    }

    /// The fake chain of the combination's head.
    pub(super) fn chain(&mut self) -> &mut FakeScanout<HostAllocator> {
        let head = self.head;
        self.chain_of(head)
    }

    /// Delivers the vblank of the head's pending flip once the GPU has finished its frame (a
    /// frame of the lost device's work counts as finished: it was never to be waited for).
    fn flip_head(&mut self) {
        for _ in 0..5_000 {
            let completed = self.s.app.runtime.completed();
            let done = self
                .h()
                .output
                .presenter_mut()
                .last_queued()
                .is_some_and(|q| {
                    q.frame
                        .gpu_work
                        .is_none_or(|point| completed.as_ref().is_ok_and(|&c| c >= point))
                });
            if done {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let crtc = self.h().crtc;
        let now = self.s.monotonic_vblank_time();
        self.s.deliver_vblank_on(crtc, now);
    }

    /// The buffers the head holds, by plane, whatever their state.
    pub(super) fn held(&mut self) -> Vec<(ScanoutPlane, WlBuffer)> {
        self.h()
            .planes
            .holds()
            .holds()
            .map(|(plane, _, buffer)| (plane, (**buffer).clone()))
            .collect()
    }

    /// The buffers the head holds, as [`Self::held`]; none while it is not driven (its
    /// connector unplugged).
    fn held_if_driven(&mut self) -> Vec<(ScanoutPlane, WlBuffer)> {
        if self.driven() {
            self.held()
        } else {
            Vec::new()
        }
    }

    /// Whether the combination's head is driven.
    fn driven(&self) -> bool {
        self.s.driven().contains_key(&self.head)
    }

    /// The combination's head is unplugged (`connected` false) or plugged in again, and the
    /// device says so; iterates until it is driven or not. Unplugged, the window goes onto
    /// the head left, fullscreen there, and its client shows a new buffer of the candidate at
    /// that head's size, as a client does. Plugged in again, its output is a new one, which
    /// the clients follow: the fullscreen window kept its home (m7 dog2), and the policy
    /// brings it back onto its head, fullscreen at the head's size; the window's client shows
    /// a new buffer of the candidate for that size.
    pub(super) fn plug(&mut self, connected: bool) {
        let head = self.head;
        if !connected {
            self.unplugged_size = Some(self.window_size());
        }
        self.s.app.kms.set_connected(head.0, connected);
        self.s.udev.connectors_changed();
        self.until("the head follows its connector", |r| {
            r.driven() == connected
        });
        let toplevel = self.toplevel;
        if !connected {
            self.iterate();
            if self.window.is_configured(toplevel) {
                self.attach_candidate(true);
            }
        }
        if connected {
            self.follow_the_new_output();
            let home_size = self.unplugged_size.take().expect("unplugged before");
            self.until("the policy brings the window home, fullscreen", |r| {
                let output = r.output;
                let windows = r.s.app.runtime.state().windows();
                let home = windows.iter().next().map(|(id, _)| id);
                home.is_some_and(|id| windows.output_of(id) == Some(output))
                    && r.window
                        .last_configure(toplevel)
                        .is_some_and(|c| c.fullscreen && c.size == home_size)
            });
            // A head left of the same size asked for no new size.
            let configured = self.window.is_configured(toplevel);
            self.attach_candidate(configured);
        }
    }

    /// A LINEAR dmabuf of `fourcc` of the window's size, which a new client asks kokeWM to
    /// import with `zwp_linux_buffer_params_v1.create`: the error kokeWM ends that client
    /// with, `None` if it imports it.
    pub(super) fn ask_dmabuf(&mut self, fourcc: Fourcc) -> Option<String> {
        let gpu = self.s.app.runtime.renderer_mut().gpu();
        let node = gpu.info().render_node;
        let modifier = Modifier::from(
            koke_gpu::testing::render_modifier(
                gpu,
                crate::vk_smithay::formats::fourcc_to_gpu(fourcc),
            )
            .0,
        );
        let size = self.window_size();
        let mut asker = self.s.connect();
        let buffer = dmabuf_created(
            &mut asker,
            node,
            fourcc,
            modifier,
            size,
            DmabufCreate::Async,
        );
        for _ in 0..100 {
            if let Err(e) = asker.flush() {
                return Some(format!("{e:?}"));
            }
            self.iterate();
            if let Err(e) = asker.read_and_dispatch() {
                return Some(format!("{e:?}"));
            }
            if asker.buffer_state(buffer) == Some(BufferState::Created) {
                return None;
            }
        }
        panic!(
            "{}: kokeWM did not answer the import of {fourcc:?}",
            self.c.id
        );
    }

    /// A white 64x48 subsurface of the window, at (16, 16), in front of its candidate
    /// (which then covers the output no more: m5a-tables 1.3, J-1854).
    pub(super) fn white_square(&mut self) -> ClientSubsurface {
        let toplevel = self.toplevel;
        let square = self
            .window
            .create_subsurface(toplevel, (16, 16))
            .expect("a subsurface");
        self.window.commit(toplevel).expect("the parent's commit");
        self.window
            .attach_subsurface_shm(
                square,
                ShmContents::White {
                    width: 64,
                    height: 48,
                },
            )
            .expect("the square's buffer");
        square
    }

    /// Whether the head's persistent scene holds what the head shows (ADR-028 decision 12:
    /// not after a frame scanned a client buffer out).
    pub(super) fn scene_known(&mut self) -> bool {
        self.h().output.scene_mut().is_known()
    }

    /// Unmaps the window's subsurface `square`.
    pub(super) fn unmap(&mut self, square: ClientSubsurface) {
        self.window.unmap_subsurface(square).expect("unmapped");
    }

    /// A screenshot of the screen (as the portal's Screenshot asks, without the cursor),
    /// written into the run's directory: its path, once written.
    pub(super) fn screenshot(&mut self) -> std::path::PathBuf {
        use koke_dbus::Reply;
        use koke_dbus::mutter::{ShotKind, ShotName, ShotRequest};

        let state = self.s.app.runtime.state_mut();
        state.set_screenshot_dir(self.config_dir.path().to_owned());
        let (answer, reply) = Reply::channel();
        state.take_screenshot(
            ShotRequest {
                kind: ShotKind::Screen,
                include_cursor: false,
                name: ShotName::parse("shot").expect("a name"),
            },
            answer,
        );
        // The D-Bus thread's wait, while the loop draws and reads back.
        let waiting = std::thread::spawn(move || reply.wait_blocking(Duration::from_secs(10)));
        self.until("the screenshot is written", |_| waiting.is_finished());
        waiting
            .join()
            .expect("the wait")
            .expect("an answer")
            .expect("written")
    }

    /// Sets the depth of the head's scanout buffers on its chain alone, behind the app's
    /// back (once no flip is pending).
    pub(super) fn force_depth(&mut self, depth: ScanoutDepth) {
        self.settle();
        self.chain().set_format(depth).expect("the chain's depth");
    }

    /// The client buffers that the heads let go of without a turn-off seen still hold
    /// (m5a-tables 3.2 H-E10): what `app.scanout_holds` counts beyond the driven heads' holds.
    pub(super) fn parked_holds(&mut self) -> u64 {
        let driven: u64 = self
            .s
            .app
            .heads
            .iter_mut()
            .map(|(_, h)| h.planes.holds().holds().count() as u64)
            .sum();
        self.census(crate::app::census_keys::SCANOUT_HOLDS) - driven
    }

    /// How many buffers the head holds on screen.
    fn held_on_screen(&mut self) -> usize {
        self.h()
            .planes
            .holds()
            .holds()
            .filter(|(_, state, _)| matches!(state, HoldState::OnScreen(_)))
            .count()
    }

    /// What the planes of the frame queued last showed.
    pub(super) fn last_planes(&mut self) -> QueuedPlanes {
        self.chain()
            .queued_planes()
            .last()
            .cloned()
            .expect("a frame queued")
    }

    /// How many times the frame of `planes` drew the head's cursor element (cp-m5a-4-review
    /// G3-1: what the frame drew, not whether the scene has a cursor).
    pub(super) fn cursor_tiles(&mut self, planes: &QueuedPlanes) -> usize {
        let cursor = self.h().output.cursor_element_id().clone();
        planes.drawn.iter().filter(|&id| *id == cursor).count()
    }

    /// A new frame: the pointer moves back to its place and the window's content changes.
    pub(super) fn refresh(&mut self) {
        self.settle();
        self.move_pointer(0.5);
        self.settle();
        self.move_pointer(0.0);
        self.commit_content();
        self.settle();
    }

    /// What the plane policy reads of the head, for a failure's message.
    pub(super) fn policy_inputs(&mut self) -> String {
        let output = self.output;
        let scene = self.s.app.runtime.state_mut().scene_for(output);
        let h = self.h();
        let scale = h.output.frame().scale();
        let facts = crate::app::cursor::facts::cursor_facts(scene.cursor.as_ref(), scale);
        format!(
            "cursor {facts:?}, cursor plane {:?}, rest {:?}, encode {:?}, transform {:?}",
            h.output.presenter_mut().cursor_plane(),
            h.output.cursor_rest(),
            crate::output::planes::EncodeFacts::of(h.output.encode()),
            h.output.output().current_transform(),
        )
    }

    /// What the head shows once it settled: the planes of the frame queued last, the holds
    /// on screen and the CRTC's VRR.
    pub(super) fn shown(&mut self) -> Shown {
        self.settle();
        let planes = self.last_planes();
        let cursor_plane = planes.cursor == CursorOutcome::OnPlane;
        Shown {
            primary: planes.primary.is_some(),
            overlays: planes.overlays.len(),
            cursor_plane,
            cursor_tiles: self.cursor_tiles(&planes),
            holds: self.held_on_screen(),
            vrr: self.chain().vrr_enabled(),
        }
    }

    /// Iterates until the head's VRR is `on`, VRR's policy and its flips taking their time
    /// (a cooldown after an exit), with nothing pending.
    pub(super) fn until_vrr(&mut self, on: bool) {
        self.until("the head's VRR settles", |r| {
            r.chain().vrr_enabled() == on && !r.flip_pending()
        });
    }

    /// Whether the window's next buffer is presented with ZERO_COPY: its commit asks for a
    /// presentation feedback (one discarded, as under the lock, is not).
    pub(super) fn zero_copy(&mut self) -> bool {
        let surface = self.candidate_surface();
        let feedback = self
            .window
            .request_presentation_feedback(surface)
            .expect("a feedback");
        self.commit_content();
        self.until("the feedback is told", |r| {
            r.window.feedback_event(feedback).is_some()
        });
        match self.window.feedback_event(feedback) {
            Some(FeedbackEvent::Presented(presented)) => {
                presented.flags & FeedbackKind::ZeroCopy.bits() != 0
            }
            Some(FeedbackEvent::Discarded) => false,
            None => unreachable!("told"),
        }
    }

    /// The plane fault of the combination, in the next frame: the plane refuses what it
    /// would take, the frame shows it composited, and the frame after takes it again.
    /// Returns the planes of the faulted frame.
    pub(super) fn fault(&mut self) -> Option<QueuedPlanes> {
        let refusal = match self.c.fault {
            PlaneFault::None => return None,
            PlaneFault::Primary => PlaneRefusal::Primary(RenderingFallback::ScanoutFailed),
            PlaneFault::Overlays => PlaneRefusal::Overlay(RenderingFallback::ScanoutFailed),
            PlaneFault::Cursor => PlaneRefusal::Cursor(NotTakenAt::Test),
        };
        self.settle();
        let queued = self.chain().queued_planes().len();
        self.chain().refuse_next(refusal);
        self.move_pointer(1.0);
        self.commit_content();
        self.until("the faulted frame is queued", |r| {
            r.chain().queued_planes().len() > queued
        });
        let faulted = self.chain().queued_planes()[queued].clone();
        self.settle();
        Some(faulted)
    }

    /// Moves the pointer by `dx` logical pixels.
    pub(super) fn move_pointer(&mut self, dx: f64) {
        let output = self.output;
        self.s.app.on_input(InputEvent::PointerMotionAbsolute {
            output,
            at: Point::new(POINTER.0 + dx, POINTER.1),
            time_us: 2_000,
        });
    }

    /// The loss at the combination's point (none without one, everything else the same):
    /// each point's steps, then the frames after it, until the head settled.
    pub(super) fn lose_at_point(&mut self) {
        self.settle();
        match self.c.loss {
            LossPoint::BeforePrepare => {
                // The configuration rebuilds the device first, then turns the head off and on
                // in its new mode, which retires what it held (`Disabled`): what the rebuild
                // kept is not seen apart from it, so no row holds anything here.
                assert_eq!(
                    self.held(),
                    [],
                    "{}",
                    self.label("nothing held before the mode change")
                );
                self.inject();
                let change = OutputChange {
                    output: self.output_name.clone(),
                    settings: OutputSettings {
                        mode: Some(ModeSpec {
                            width: self.mode.0.into(),
                            height: self.mode.1.into(),
                            refresh_mhz: Some(OTHER_REFRESH_MHZ),
                        }),
                        ..OutputSettings::default()
                    },
                    save: false,
                };
                self.s.app.change_output(&change).expect("the mode changed");
                // m5a-tables 5.3 (5) 準備の前: the configuration rebuilt the device before it
                // prepared the new mode's buffer (J-2107), so that it prepared it with the
                // new renderer's formats.
                assert!(
                    !self.lose || self.s.app.recovery.rebuilds() >= 1,
                    "{}",
                    self.label("the configuration rebuilt the device before its prepare")
                );
                // The new mode's chain is a new one: every frame it queues is after the loss.
                self.loss.queued_at_inject = 0;
                self.follow_the_new_output();
            }
            LossPoint::BeforeQueue => {
                self.commit_content();
                self.window.flush().expect("flushed");
                self.inject();
            }
            LossPoint::AfterQueue => {
                self.s.auto_flip = false;
                self.commit_content();
                let queued = self.chain().queued().len();
                self.until("the next frame is queued", |r| {
                    r.chain().queued().len() > queued
                });
                self.inject();
                self.until("the device is rebuilt", |r| !r.lose || r.rebuilt());
                self.flip_head();
                self.s.auto_flip = true;
            }
            LossPoint::BeforeReplace => {
                self.inject();
                self.commit_content();
            }
            LossPoint::Paused => {
                self.s.pause();
                for _ in 0..3 {
                    self.iterate();
                }
                self.inject();
                for _ in 0..3 {
                    self.iterate();
                }
                let queued = self.chain().queued().len();
                self.s.activate();
                self.until("the activation's frame is flipped", |r| {
                    r.chain().queued().len() > queued && !r.flip_pending()
                });
                self.commit_content();
            }
            LossPoint::PoweredOff => {
                self.s
                    .app
                    .set_power(self.head, Power::Off)
                    .expect("powered off");
                for _ in 0..3 {
                    self.iterate();
                }
                self.inject();
                for _ in 0..3 {
                    self.iterate();
                }
                self.s
                    .app
                    .set_power(self.head, Power::On)
                    .expect("powered on");
                self.commit_content();
            }
        }
        self.recover();
    }

    /// With the loss, iterates until the device was rebuilt and a frame of the new device
    /// flipped; then until the heads settle.
    pub(super) fn recover(&mut self) {
        self.until("the loss is behind", |r| !r.lose || r.recovered());
        self.settle();
    }

    /// The run's name and whether it loses, with `phase`, for a failure's message.
    pub(super) fn label(&self, phase: &str) -> String {
        let run = if self.lose { "lost" } else { "kept" };
        format!("{} ({run}): {phase}", self.c.id)
    }

    /// The head shows `expected` once its VRR is as expected and a new frame settled.
    pub(super) fn expect_shown(&mut self, expected: &Shown, phase: &str) {
        self.until_vrr(expected.vrr);
        self.refresh();
        let shown = self.shown();
        if shown != *expected {
            let (planes, inputs) = (self.last_planes(), self.policy_inputs());
            panic!(
                "{}: shown {shown:?}, expected {expected:?}; the last frame's planes \
                 {planes:?}; {inputs}",
                self.label(phase)
            );
        }
    }

    /// The combination's head.
    pub(super) fn head(&self) -> HeadId {
        self.head
    }

    /// How many entries the journal has.
    pub(super) fn journal_len(&self) -> usize {
        self.s.journal.entries().len()
    }

    /// The journal's entries from entry `from` on.
    pub(super) fn journal_since(&self, from: usize) -> Vec<TtyEntry> {
        self.s.journal.entries()[from..].to_vec()
    }

    /// Whether the first draw recorded at or after entry `from` drew the whole output.
    pub(super) fn first_draw_since(&self, from: usize) -> Option<bool> {
        self.s.journal.entries()[from..]
            .iter()
            .find_map(|e| match e {
                TtyEntry::Draw { full } => Some(*full),
                _ => None,
            })
    }

    /// Whether VRR's policy wants VRR of the head now.
    pub(super) fn vrr_wanted(&self) -> bool {
        self.s
            .app
            .vrr_report(self.head)
            .is_some_and(|report| report.wanted)
    }

    /// The window's client.
    pub(super) fn window(&mut self) -> &mut TestClient {
        &mut self.window
    }

    /// Whether the loop flips a finished frame at each iteration (as a display would).
    pub(super) fn set_auto_flip(&mut self, on: bool) {
        self.s.auto_flip = on;
    }

    /// The window's next buffer: an XRGB8888 dmabuf `extra` pixels wider than the window
    /// (its surface reaches past its output's right edge).
    pub(super) fn commit_wider(&mut self, extra: i32) -> ClientBuffer {
        let (w, h) = self.window_size();
        let buffer = self.dmabuf(Fourcc::Xrgb8888, (w + extra, h));
        self.window
            .attach_buffer(self.toplevel, buffer)
            .expect("a buffer commit");
        buffer
    }

    /// The session locks with a lock surface on the head whose buffer is a dmabuf of the
    /// output's size (a lock surface the primary plane may scan out).
    pub(super) fn lock_with_dmabuf(&mut self) {
        let mut locker = self.s.connect();
        locker.lock_session().expect("a lock");
        let surface = locker
            .lock_surface(&self.output_name)
            .expect("a lock surface");
        self.locker = Some((locker, surface));
        self.until("the lock surface is configured", |r| {
            let (locker, surface) = r.locker.as_ref().expect("the locker");
            !locker.lock_surface_sizes(*surface).is_empty()
        });
        let node = self.s.app.runtime.renderer_mut().gpu().info().render_node;
        let (locker, surface) = self.locker.as_mut().expect("the locker");
        let (w, h) = *locker
            .lock_surface_sizes(*surface)
            .last()
            .expect("a configure");
        let size = (
            i32::try_from(w).expect("a width"),
            i32::try_from(h).expect("a height"),
        );
        let gpu = self.s.app.runtime.renderer_mut().gpu();
        let modifier = Modifier::from(
            koke_gpu::testing::render_modifier(
                gpu,
                crate::vk_smithay::formats::fourcc_to_gpu(Fourcc::Xrgb8888),
            )
            .0,
        );
        let buffer = dmabuf_of(locker, node, Fourcc::Xrgb8888, modifier, size);
        locker
            .attach_lock_surface_buffer(*surface, buffer)
            .expect("the lock surface's buffer");
        self.until("the session is locked", |r| {
            r.locker.as_ref().is_some_and(|(l, _)| l.is_locked())
        });
    }

    /// The lock client unlocks the session.
    pub(super) fn unlock(&mut self) {
        let (locker, _) = self.locker.as_mut().expect("a lock");
        locker.unlock_session().expect("unlocked");
        self.until("the session is unlocked", |r| {
            !r.s.app.runtime.state().session_locked()
        });
        self.locker = None;
    }

    /// kokectl's `output NAME hdr on|off`, and the switch carried out over its frames.
    pub(super) fn set_hdr(&mut self, on: bool) {
        let change = OutputChange {
            output: self.output_name.clone(),
            settings: OutputSettings {
                hdr: Some(on),
                ..OutputSettings::default()
            },
            save: false,
        };
        self.s
            .app
            .change_output(&change)
            .expect("the color changed");
    }

    /// Iterates until the head's color switch is over.
    pub(super) fn until_switched(&mut self) {
        self.until("the color switch is over", |r| !r.h().hdr.held());
        self.settle();
    }

    /// Powers the head on or off (`kokectl output NAME power`).
    pub(super) fn power(&mut self, on: bool) -> Result<(), crate::app::control::ControlError> {
        let power = if on { Power::On } else { Power::Off };
        let head = self.head;
        self.s.app.set_power(head, power)
    }

    /// The seat pauses the session (another VT), and the loop sees it.
    pub(super) fn pause(&mut self) {
        self.s.pause();
        for _ in 0..3 {
            self.iterate();
        }
    }

    /// The seat activates the session again, and the activation's frame flips.
    pub(super) fn activate(&mut self) {
        let queued = self.chain().queued().len();
        self.s.activate();
        self.until("the activation's frame is flipped", |r| {
            r.chain().queued().len() > queued && !r.flip_pending()
        });
    }

    /// The pointer at `(x, y)` of the head's output (logical).
    pub(super) fn pointer_at(&mut self, x: f64, y: f64) {
        let output = self.output;
        self.s.app.on_input(InputEvent::PointerMotionAbsolute {
            output,
            at: Point::new(x, y),
            time_us: 3_000,
        });
    }

    /// What the planes of `head`'s frame queued last showed, and where its cursor plane
    /// shows the cursor on screen.
    pub(super) fn planes_of(
        &mut self,
        head: HeadId,
    ) -> (
        QueuedPlanes,
        Option<smithay::utils::Rectangle<i32, smithay::utils::Physical>>,
    ) {
        let chain = self.chain_of(head);
        let planes = chain
            .queued_planes()
            .last()
            .cloned()
            .expect("a frame queued");
        (planes, chain.on_screen_cursor())
    }

    /// The census count of `key`.
    pub(super) fn census(&self, key: koke_resource::census::CensusKey) -> u64 {
        self.s.app.runtime.state().census().snapshot().count(key)
    }

    /// The states of the head's holds.
    pub(super) fn hold_states(&mut self) -> Vec<HoldState> {
        self.h()
            .planes
            .holds()
            .holds()
            .map(|(_, state, _)| state)
            .collect()
    }

    /// Delivers the vblank of `head`'s pending flip, once the GPU has finished its frame.
    pub(super) fn flip_head_of(&mut self, head: HeadId) {
        let current = std::mem::replace(&mut self.head, head);
        self.flip_head();
        self.head = current;
    }

    /// Whether `head` has a flip pending.
    pub(super) fn flip_pending_on(&mut self, head: HeadId) -> bool {
        self.s
            .app
            .heads
            .get_mut(head)
            .is_some_and(|h| h.output.presenter_mut().flip_pending())
    }

    /// Injects the loss as `kokectl debug gpu-lost` does, with what was held then; and, from
    /// the next iteration on, looks for the rebuild.
    pub(super) fn inject(&mut self) {
        if !self.lose {
            return;
        }
        self.loss.injected = true;
        self.loss.held_before = self.held_if_driven();
        // An unplugged head's chain is gone: the one it is driven with again is new.
        self.loss.queued_at_inject = if self.driven() {
            self.chain().queued_planes().len()
        } else {
            0
        };
        if let Some(second) = self.second {
            self.loss.queued_at_inject_second = self.chain_of(second).queued_planes().len();
        }
        self.s.app.inject_gpu_lost();
    }

    /// Whether the device was rebuilt.
    fn rebuilt(&mut self) -> bool {
        self.note_rebuild();
        self.s.app.recovery.rebuilds() >= 1
    }

    /// Whether the device was rebuilt and a frame of the new device flipped: the first
    /// frame queued after the rebuild is noted.
    fn recovered(&mut self) -> bool {
        if !self.rebuilt() {
            return false;
        }
        if self.loss.first_after.is_none() {
            let index = self.loss.queued_at_inject;
            self.loss.first_after = self.chain().queued_planes().get(index).cloned();
        }
        if let Some(second) = self.second
            && self.loss.second_first_after.is_none()
        {
            let index = self.loss.queued_at_inject_second;
            self.loss.second_first_after =
                self.chain_of(second).queued_planes().get(index).cloned();
        }
        self.s.app.recovery.deadline().is_none() && !self.flip_pending()
    }

    /// The devices alive (`gpu.devices`).
    pub(super) fn devices(&self) -> u64 {
        self.s
            .app
            .runtime
            .state()
            .census()
            .snapshot()
            .count(koke_gpu::census_keys::DEVICES)
    }

    /// The modesets queued since the run started.
    pub(super) fn modesets(&self) -> usize {
        self.s
            .journal
            .entries()
            .iter()
            .filter(|e| matches!(e, TtyEntry::Queue { modeset: true }))
            .count()
    }

    /// The VRR tries since the run started.
    pub(super) fn vrr_tries(&self) -> usize {
        self.s
            .journal
            .entries()
            .iter()
            .filter(|e| matches!(e, TtyEntry::TryVrr { .. }))
            .count()
    }

    /// The values the head's VRR_ENABLED took, one per change, since the device started.
    pub(super) fn vrr_changes(&mut self) -> Vec<bool> {
        let crtc = self.h().crtc;
        self.s.app.kms.vrr_changes(crtc)
    }

    /// The frames' flags since the run started.
    pub(super) fn drawn_flags(&mut self) -> Vec<PlaneFlags> {
        self.chain().drawn_flags().to_vec()
    }

    /// Ends the session as kokewm does.
    pub(super) fn end(self) {
        let Self {
            s,
            window,
            locker,
            grim,
            exports,
            ..
        } = self;
        drop((window, locker, grim));
        drop(exports);
        s.end();
    }
}
