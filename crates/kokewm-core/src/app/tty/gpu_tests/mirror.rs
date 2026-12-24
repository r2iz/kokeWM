// SPDX-License-Identifier: GPL-3.0-or-later
//! ADR-041 on the real GPU, with two heads on the fake KMS device: DP-4 (320x240) mirrors
//! DP-2 (600x360), or the reverse. What the mirror's scanout buffer holds is read back: the
//! source's picture letterboxed, turned either way, in the mirror's own color; the picture of
//! a source that scans a client's buffer out; the lock screen and nothing of the desktop
//! before it. A mirror is no output of the desktop, follows its source's hotplug and power,
//! draws nothing while its source is idle, and comes back after a VT round trip and a lost
//! device. A change KMS refuses leaves it as it was.

use std::time::Duration;

use koke_color::OutputAdapt;
use koke_geom::{GlobalLogical, Point, Rect};
use koke_gpu::testing::{GpuTestEnv, SecondDevice, inject_loss_at_submission};
use koke_ipc::{ErrorCode, OutputSelector, Request, Response, Value};
use koke_render::reference::Image8;
use koke_time::Clock as _;
use koke_timing::{ClockEvent, FrameClock as _};
use smithay::backend::allocator::{Buffer as _, Fourcc};
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    Primaries, TransferFunction,
};

use super::heads::on_desk;
use super::{FakeChain, Session, since};
use crate::app::census_keys::{MIRROR_IMAGES, OUTPUT_GLOBALS};
use crate::app::clock::MonotonicClock;
use crate::app::ipc::answer;
use crate::app::policy::bridge::Effect;
use crate::input::InputEvent;
use crate::output::configure::{HeadId, Shows};
use crate::output::render_state::InvalidateReason;
use crate::testkit::client::{ClientToplevel, ParamsRequest, ShmContents, TestClient};
use crate::testkit::fake_cursor::FakeCursorTheme;
use crate::testkit::fake_scanout::FakePlanes;
use crate::testkit::fake_tty::ConfigRefusal;
use crate::testkit::tty_journal::TtyEntry;
use crate::vk_smithay::testing::{read_image, read_image_10bit};
use crate::wm::ops::WmOp;

const DP2: HeadId = HeadId(521);
const DP4: HeadId = HeadId(535);
/// DP-2's mode, at scale 1.
const DP2_MODE: (i32, i32) = (600, 360);
/// Points of DP-4 (320x240) that show the left and the right half of DP-2's picture, whose
/// 600x360 become 320x192 there, 24 pixels below the top.
const LEFT: (u32, u32) = (80, 120);
const RIGHT: (u32, u32) = (240, 120);
/// The bars above and below the picture.
const BARS: [(u32, u32); 4] = [(0, 0), (160, 22), (160, 217), (319, 239)];
const WHITE: [u8; 3] = [255; 3];
const BLACK: [u8; 3] = [0; 3];
const PERCEPTUAL: u32 = 0;

/// `outputs.toml`: HDMI-A-2 off, DP-2 at the origin with `dp2` and DP-4 with `dp4`.
fn outputs(dp2: &str, dp4: &str) -> tempfile::TempDir {
    let text = format!(
        "[[output]]\nmatch = {{ connector = \"HDMI-A-2\" }}\nenabled = false\n\n\
         [[output]]\nmatch = {{ connector = \"DP-2\" }}\nposition = [0, 0]\n{dp2}\n\n\
         [[output]]\nmatch = {{ connector = \"DP-4\" }}\n{dp4}\n"
    );
    let dir = tempfile::tempdir().expect("a directory");
    std::fs::write(dir.path().join("outputs.toml"), text).expect("written");
    dir
}

/// A session on this machine's three heads whose first frames are flipped.
fn start(dir: &tempfile::TempDir) -> Session {
    let mut s = on_desk(dir.path(), &[]);
    s.until_no_flip_pending("the first frames are flipped");
    s
}

/// A session in which DP-4 mirrors DP-2.
fn mirrored() -> (Session, tempfile::TempDir) {
    let dir = outputs("", "mirror = \"DP-2\"");
    (start(&dir), dir)
}

impl Session {
    fn scanout_of(&mut self, head: HeadId) -> &mut FakeChain {
        let h = self.app.heads.get_mut(head).expect("a driven head");
        h.output.presenter_mut().chain_mut().inner_mut()
    }

    /// The frames each of DP-2 and DP-4 queued so far.
    fn frames(&mut self) -> [usize; 2] {
        [DP2, DP4].map(|head| self.scanout_of(head).queued().len())
    }

    /// Whether every head shows its latest frame and has none to draw.
    fn at_rest(&mut self) -> bool {
        self.app.heads.ids().into_iter().all(|head| {
            let h = self.app.heads.get_mut(head).expect("a head");
            !h.output.presenter_mut().flip_pending() && !h.clock.has_work()
        })
    }

    /// Iterates until the heads have been at rest for a while (a mirror draws in an iteration
    /// after its source's).
    fn until_at_rest(&mut self, client: &mut TestClient) {
        let mut rests = 0;
        self.until(client, "the heads are at rest", |s, _| {
            rests = if s.at_rest() { rests + 1 } else { 0 };
            rests > 5
        });
    }

    /// The picture on `head`'s screen, of 8 bits a channel.
    fn picture_on(&mut self, head: HeadId, second: &SecondDevice) -> Image8 {
        // Not kept: a buffer the test holds would outlive the exit.
        let buffer = self
            .scanout_of(head)
            .on_screen()
            .expect("a composited frame");
        read_image(second, &buffer)
    }

    /// Maps a white window of `size` at `at`, and waits until the heads show it.
    fn show_white(
        &mut self,
        client: &mut TestClient,
        at: (f64, f64),
        (width, height): (i32, i32),
    ) -> ClientToplevel {
        let toplevel = client.create_toplevel().expect("a toplevel");
        self.until(client, "the toplevel is configured", |_, c| {
            c.is_configured(toplevel)
        });
        client
            .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
            .expect("the buffer commit");
        self.until(client, "the window is mapped", |s, _| {
            !s.app.runtime.state().windows().world().windows.is_empty()
        });
        let state = self.app.runtime.state_mut();
        let window = state.windows().world().windows[0].clone();
        let at: Point<f64, GlobalLogical> = Point::new(at.0, at.1);
        let placed = Rect::new(at, window.rect.size()).expect("a frame");
        state.apply_effect(Effect::Wm(WmOp::Place(window.id, placed)));
        self.until_at_rest(client);
        toplevel
    }

    /// `kokectl output NAME mirror SOURCE|off`.
    fn mirror(&mut self, output: &str, source: Option<&str>) -> Response {
        let request = Request::OutputMirror {
            output: output.into(),
            source: source.map(Into::into),
            save: false,
        };
        answer(&mut self.app, request)
    }

    fn power_of(&mut self, output: OutputSelector, on: bool) -> Response {
        answer(&mut self.app, Request::OutputPower { output, on })
    }

    fn plug_head(&mut self, head: HeadId, connected: bool) {
        self.app.kms.set_connected(head.0, connected);
        self.udev.connectors_changed();
    }

    /// What each driven head shows.
    fn shows(&self, head: HeadId) -> Option<Shows> {
        let shown = self.app.shown.get(head)?;
        shown.enabled.then_some(shown.shows)
    }

    /// The rectangle of the one window.
    fn only_window(&self) -> Rect<f64, GlobalLogical> {
        let world = self.app.runtime.state().windows().world();
        let [window] = &world.windows[..] else {
            panic!("one window, not {:?}", world.windows);
        };
        window.rect
    }
}

fn rgb(image: &Image8, (x, y): (u32, u32)) -> [u8; 3] {
    let [r, g, b, _] = image.rgba(x, y);
    [r, g, b]
}

fn assert_bars(image: &Image8) {
    for at in BARS {
        assert_eq!(rgb(image, at), BLACK, "the bar at {at:?}");
    }
}

/// The source's picture is in the middle of the mirror with its aspect kept, between black
/// bars, and what changes in it changes on the mirror.
#[test]
fn a_mirror_shows_its_source_letterboxed() {
    let env = GpuTestEnv::new("a_mirror_shows_its_source_letterboxed");
    let second = env.second_device();
    let (mut s, _dir) = mirrored();
    let mut client = s.connect();

    let window = s.show_white(&mut client, (0.0, 0.0), (300, 360));
    let shown = s.picture_on(DP4, &second);
    assert_eq!((shown.width, shown.height), (320, 240));
    assert_eq!(rgb(&shown, LEFT), WHITE);
    assert_eq!(rgb(&shown, RIGHT), BLACK);
    assert_bars(&shown);

    client
        .fill(window, [0, 0, 255, 255], [0, 0, 300, 360])
        .expect("a red frame");
    s.until_at_rest(&mut client);
    let shown = s.picture_on(DP4, &second);
    assert_eq!(rgb(&shown, LEFT), [255, 0, 0]);
    assert_bars(&shown);
    s.end();
}

/// The mirror's own transform turns the picture, and the source's is undone.
#[test]
fn the_picture_is_upright_whichever_of_the_two_is_turned() {
    let env = GpuTestEnv::new("the_picture_is_upright_whichever_of_the_two_is_turned");
    let second = env.second_device();

    let dir = outputs("", "mirror = \"DP-2\"\ntransform = \"180\"");
    let mut s = start(&dir);
    let mut client = s.connect();
    s.show_white(&mut client, (0.0, 0.0), (300, 360));
    let shown = s.picture_on(DP4, &second);
    assert_eq!(rgb(&shown, LEFT), BLACK, "upside down in the buffer");
    assert_eq!(rgb(&shown, RIGHT), WHITE);
    assert_bars(&shown);
    s.end();

    // DP-2 shows 360x600: 144x240 on DP-4, 88 pixels from the left.
    let dir = outputs("transform = \"90\"", "mirror = \"DP-2\"");
    let mut s = start(&dir);
    let mut client = s.connect();
    s.show_white(&mut client, (0.0, 0.0), (360, 300));
    let shown = s.picture_on(DP4, &second);
    assert_eq!(rgb(&shown, (160, 60)), WHITE, "the upper half");
    assert_eq!(rgb(&shown, (160, 180)), BLACK, "the lower half");
    for bar in [(0, 60), (85, 60), (234, 60), (319, 60)] {
        assert_eq!(rgb(&shown, bar), BLACK, "the bar at {bar:?}");
    }
    s.end();
}

/// An HDR10 source on an SDR mirror: SDR white is white, and a PQ window is adapted to the
/// mirror (tone-mapped, its gamut mapped) as it would be shown there, not to its source.
#[test]
fn an_hdr_source_is_tone_mapped_for_an_sdr_mirror() {
    let env = GpuTestEnv::new("an_hdr_source_is_tone_mapped_for_an_sdr_mirror");
    let second = env.second_device();
    let dir = outputs("hdr = true", "mirror = \"DP-2\"");
    let mut s = start(&dir);
    let mut client = s.connect();
    let window = s.show_white(&mut client, (0.0, 0.0), (300, 360));
    assert_eq!(rgb(&s.picture_on(DP4, &second), LEFT), WHITE, "SDR white");

    let manager = client.bind_color_manager(2).expect("a color manager");
    let surface = client
        .get_color_surface(manager, window)
        .expect("a color surface");
    let creator = client.create_params(manager).expect("a creator");
    for request in [
        ParamsRequest::TfNamed(TransferFunction::St2084Pq.into()),
        ParamsRequest::PrimariesNamed(Primaries::Bt2020.into()),
    ] {
        client.params(creator, request).expect("a request");
    }
    let description = client.create_from_params(creator).expect("a description");
    s.until_at_rest(&mut client);
    client
        .set_surface_description(surface, description, PERCEPTUAL)
        .expect("a set");
    let decode = super::hdr_window::pq_decode();
    let head = s.app.heads.get_mut(DP4).expect("DP-4");
    let adapt = OutputAdapt::for_window(head.output.adapt_target(), [&decode]);
    let encode = *head.output.encode();
    // From below SDR white to well above it: PQ's codes of about 100, 200, 400 and 1000 cd/m².
    for code in [130_u8, 148, 166, 192] {
        client
            .fill(window, [code, code, code, 255], [0, 0, 300, 360])
            .expect("a gray frame");
        s.until_at_rest(&mut client);
        let shown = rgb(&s.picture_on(DP4, &second), LEFT);
        let v = f64::from(code) / 255.0;
        let [r, g, b, _] = adapt.apply(decode.apply([v, v, v, 1.0]));
        let want = encode.apply([r, g, b]).map(|v| (v * 255.0).round() as u8);
        for (shown, want) in shown.into_iter().zip(want) {
            assert!(
                shown.abs_diff(want) <= 2,
                "the PQ gray {code}: {shown}, not {want}"
            );
        }
    }
    s.end();
}

/// An SDR source on an HDR10 mirror: SDR white at the mirror's reference white, on BT.2020,
/// in 10 bits.
#[test]
fn an_sdr_source_is_shown_at_the_hdr_mirrors_reference_white() {
    let env = GpuTestEnv::new("an_sdr_source_is_shown_at_the_hdr_mirrors_reference_white");
    let second = env.second_device();
    let dir = outputs("hdr = true\nmirror = \"DP-4\"", "position = [0, 0]");
    let mut s = start(&dir);
    let mut client = s.connect();
    s.show_white(&mut client, (0.0, 0.0), (320, 240));

    let encode = *s.app.heads.get(DP2).expect("DP-2").output.encode();
    assert!(encode.pq().is_some(), "DP-2 encodes PQ");
    let buffer = s.scanout_of(DP2).on_screen().expect("a composited frame");
    assert_eq!(buffer.format().code, Fourcc::Xrgb2101010);
    let shown = read_image_10bit(&second, &buffer);
    drop(buffer);
    // 320x240 are 480x360 on DP-2, 60 pixels from the left.
    let [r, g, b, _] = shown.rgba(300, 180);
    let want = encode.apply([1.0; 3]).map(|v| (v * 1023.0).round() as u16);
    for (shown, want) in [r, g, b].into_iter().zip(want) {
        assert!(shown.abs_diff(want) <= 1, "white: {shown}, not {want}");
    }
    let [r, g, b, _] = shown.rgba(30, 180);
    assert_eq!([r, g, b], [0; 3], "a bar");
    s.end();
}

/// An idle source costs no frame of the mirror; a frame of the source is one of the mirror,
/// and the pointer's motion alone is shown too.
#[test]
fn a_mirror_draws_only_what_its_source_draws() {
    let env = GpuTestEnv::new("a_mirror_draws_only_what_its_source_draws");
    let second = env.second_device();
    let (mut s, _dir) = mirrored();
    s.app
        .runtime
        .state_mut()
        .use_cursor_images(Box::new(FakeCursorTheme::with(&["default"])), 24);
    let mut client = s.connect();
    let window = s.show_white(&mut client, (0.0, 0.0), (300, 360));
    s.journal.take();

    let start = MonotonicClock.now();
    s.until(&mut client, "time passes", |_, _| {
        since(start) >= Duration::from_millis(500)
    });
    assert!(
        !s.journal
            .entries()
            .iter()
            .any(|e| matches!(e, TtyEntry::Queue { .. } | TtyEntry::Draw { .. })),
        "an idle source draws nothing: {:?}",
        s.journal.entries()
    );

    let [dp2, dp4] = s.frames();
    client
        .fill(window, [0, 255, 0, 255], [0, 0, 300, 360])
        .expect("a green frame");
    s.until_at_rest(&mut client);
    assert_eq!(s.frames(), [dp2 + 1, dp4 + 1]);

    let output = s.driven()[&DP2].0;
    let before = s.picture_on(DP4, &second);
    s.app.on_input(InputEvent::PointerMotionAbsolute {
        output,
        at: Point::new(450.0, 180.0),
        time_us: 1_000,
    });
    s.until_at_rest(&mut client);
    assert!(s.frames()[1] > dp4 + 1, "the pointer's motion is a frame");
    assert_ne!(s.picture_on(DP4, &second).bytes, before.bytes, "the cursor");
    s.end();
}

/// A source that scans its fullscreen client's buffer out goes on doing so, and the mirror
/// composites that buffer.
#[test]
fn a_directly_scanned_out_source_is_mirrored() {
    let _env = GpuTestEnv::new("a_directly_scanned_out_source_is_mirrored");
    let (mut s, _dir) = mirrored();
    s.scanout_of(DP2).set_planes(FakePlanes {
        primary: true,
        overlays: 0,
        cursor: false,
    });
    let mut client = s.connect();
    let toplevel = client.create_toplevel().expect("a toplevel");
    client.set_fullscreen(toplevel).expect("fullscreen");
    s.until(&mut client, "the toplevel is fullscreen", |_, c| {
        c.last_configure(toplevel).is_some_and(|c| c.fullscreen)
    });
    let first = s.dmabuf(&mut client, Fourcc::Xrgb8888, DP2_MODE);
    client
        .ack_configure_and_attach_buffer(toplevel, first)
        .expect("the buffer commit");
    s.until(&mut client, "DP-2 scans the buffer out", |s, _| {
        !s.scanout_of(DP2).on_screen_scanned_out().is_empty()
    });
    s.until_at_rest(&mut client);

    for _ in 0..3 {
        let [_, dp4] = s.frames();
        let next = s.dmabuf(&mut client, Fourcc::Xrgb8888, DP2_MODE);
        client
            .attach_buffer(toplevel, next)
            .expect("a buffer commit");
        s.until_at_rest(&mut client);
        assert!(
            !s.scanout_of(DP2).on_screen_scanned_out().is_empty(),
            "DP-2 still scans out"
        );
        assert!(s.scanout_of(DP4).on_screen_scanned_out().is_empty());
        assert!(s.scanout_of(DP4).on_screen().is_some());
        assert_eq!(s.frames()[1], dp4 + 1, "the mirror shows each buffer");
    }
    s.end();
}

/// A mirror has no `wl_output` and no place on the desktop: the windows of an output that
/// starts to mirror go to its source, and go home when it ends.
#[test]
fn an_output_that_mirrors_leaves_the_desktop_and_comes_back() {
    let _env = GpuTestEnv::new("an_output_that_mirrors_leaves_the_desktop_and_comes_back");
    let dir = outputs("", "position = [600, 0]");
    let mut s = start(&dir);
    let mut client = s.connect();
    let window = s.show_white(&mut client, (620.0, 20.0), (64, 48));
    let home = s.only_window();
    assert_eq!(client.entered_output_names(window), ["DP-4"]);
    assert_eq!(s.census().count(OUTPUT_GLOBALS), 2);

    assert_eq!(s.mirror("DP-4", Some("DP-2")), Response::Ok(Value::Null));

    assert_eq!(s.shows(DP4), Some(Shows::Mirror(DP2)));
    s.until(&mut client, "DP-4's global is destroyed", |s, _| {
        s.census().count(OUTPUT_GLOBALS) == 1
    });
    s.until(&mut client, "the window is on DP-2", |_, c| {
        c.entered_output_names(window) == ["DP-2"]
    });
    assert_eq!(s.census().count(MIRROR_IMAGES), 1);
    let refused = s.mirror("DP-2", Some("DP-4"));
    assert!(
        matches!(
            &refused,
            Response::Error {
                code: ErrorCode::Refused,
                ..
            }
        ),
        "a cycle: {refused:?}"
    );

    assert_eq!(s.mirror("DP-4", None), Response::Ok(Value::Null));

    assert_eq!(s.shows(DP4), Some(Shows::Desktop));
    s.until(&mut client, "the window is home", |s, c| {
        s.only_window() == home && c.entered_output_names(window) == ["DP-4"]
    });
    assert_eq!(s.census().count(OUTPUT_GLOBALS), 2);
    assert_eq!(s.census().count(MIRROR_IMAGES), 0);
    s.end();
}

/// KMS refuses the chain of the head made anew: it is lit again as it was, on the desktop or
/// as the mirror, and the app wants what it did.
#[test]
fn a_change_kms_refuses_leaves_the_mirroring_as_it_was() {
    let _env = GpuTestEnv::new("a_change_kms_refuses_leaves_the_mirroring_as_it_was");
    let dir = outputs("", "position = [600, 0]");
    let mut s = start(&dir);
    let desired = s.app.desired.clone();
    s.app.kms.refuse_prepared_chains(DP4.0);

    let refused = s.mirror("DP-4", Some("DP-2"));

    assert!(matches!(refused, Response::Error { .. }), "{refused:?}");
    assert_eq!(s.app.desired, desired);
    assert_eq!(s.shows(DP4), Some(Shows::Desktop));
    s.until_no_flip_pending("the frames are flipped");
    s.end();

    let (mut s, _dir) = mirrored();
    s.app.kms.refuse_prepared_chains(DP4.0);
    let refused = s.mirror("DP-4", None);
    assert!(matches!(refused, Response::Error { .. }), "{refused:?}");
    assert_eq!(s.shows(DP4), Some(Shows::Mirror(DP2)));
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// `kokectl output test` of a mirroring desk TESTs every head and changes nothing: the mirror
/// goes on. A refused TEST leaves it so too, and so does a change of the mirror's own settings.
#[test]
fn output_test_leaves_the_mirroring_as_it_was() {
    let env = GpuTestEnv::new("output_test_leaves_the_mirroring_as_it_was");
    let second = env.second_device();
    let (mut s, _dir) = mirrored();
    let mut client = s.connect();
    let window = s.show_white(&mut client, (0.0, 0.0), (300, 360));
    let (driven, desired) = (s.driven(), s.app.desired.clone());

    let tested = s.app.test_outputs(&[]).expect("KMS takes the heads");
    let mut names: Vec<_> = tested.outputs.iter().map(|o| o.output.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["DP-2", "DP-4"]);
    s.app
        .kms
        .refuse_configurations(ConfigRefusal::LitCrtcs { max: 1 });
    let refused = s.app.test_outputs(&[]);
    assert!(refused.is_err(), "{refused:?}");

    assert_eq!(s.driven(), driven);
    assert_eq!(s.app.desired, desired);
    assert_eq!(s.shows(DP4), Some(Shows::Mirror(DP2)));
    client
        .fill(window, [0, 0, 255, 255], [0, 0, 300, 360])
        .expect("a red frame");
    s.until_at_rest(&mut client);
    assert_eq!(rgb(&s.picture_on(DP4, &second), LEFT), [255, 0, 0]);
    s.end();
}

/// The source unplugged: the mirror is an output of the desktop with the source's windows,
/// or black where `outputs.toml` asks that; the source back: a mirror again.
#[test]
fn a_mirror_follows_its_sources_hotplug() {
    let env = GpuTestEnv::new("a_mirror_follows_its_sources_hotplug");
    let second = env.second_device();
    for (fallback, away) in [
        ("", Shows::Desktop),
        ("mirror_fallback = \"black\"", Shows::Black),
    ] {
        let dir = outputs("", &format!("mirror = \"DP-2\"\n{fallback}"));
        let mut s = start(&dir);
        let mut client = s.connect();
        s.show_white(&mut client, (0.0, 0.0), (300, 200));

        s.plug_head(DP2, false);
        s.until(&mut client, "DP-4 is without its source", |s, _| {
            s.shows(DP4) == Some(away)
        });
        s.until_at_rest(&mut client);
        assert_eq!(s.driven().len(), 1);
        let shown = s.picture_on(DP4, &second);
        if away == Shows::Black {
            assert!(
                (0..240).all(|y| (0..320).all(|x| rgb(&shown, (x, y)) == BLACK)),
                "nothing of the desktop"
            );
        } else {
            assert_eq!(rgb(&shown, (100, 100)), WHITE, "the source's window");
        }

        s.plug_head(DP2, true);
        s.until(&mut client, "DP-4 mirrors DP-2 again", |s, _| {
            s.shows(DP4) == Some(Shows::Mirror(DP2)) && s.driven().len() == 2
        });
        s.until_at_rest(&mut client);
        assert_eq!(rgb(&s.picture_on(DP4, &second), LEFT), WHITE);
        s.end();
    }
}

/// The session lock holds only once the mirror hides the desktop too: a locker is not told
/// `locked` while the mirror's flip is pending, and the mirror shows black, then the lock
/// screen.
#[test]
fn a_locked_session_shows_nothing_of_the_desktop_on_the_mirror() {
    let env = GpuTestEnv::new("a_locked_session_shows_nothing_of_the_desktop_on_the_mirror");
    let second = env.second_device();
    let (mut s, _dir) = mirrored();
    let mut client = s.connect();
    s.show_white(&mut client, (0.0, 0.0), (300, 360));
    let mut locker = s.connect();
    s.auto_flip = false;
    let [_, dp4] = s.frames();

    locker.lock_session().expect("a lock");
    s.until(
        &mut locker,
        "the mirror's locked frame is queued",
        |s, _| {
            // Only DP-2 flips: DP-4's flip stays pending.
            s.flip_once_drawn(DP2);
            s.frames()[1] > dp4
        },
    );
    for _ in 0..20 {
        s.flip_once_drawn(DP2);
        s.iterate(Some(&mut locker));
    }
    assert!(!locker.is_locked(), "the mirror still shows the desktop");
    s.auto_flip = true;
    s.until(&mut locker, "the lock holds", |_, c| c.is_locked());
    assert_eq!(rgb(&s.picture_on(DP4, &second), LEFT), BLACK);

    let surface = locker.lock_surface("DP-2").expect("a lock surface");
    s.until(&mut locker, "the lock surface is configured", |_, c| {
        !c.lock_surface_sizes(surface).is_empty()
    });
    locker
        .ack_lock_surface_and_attach(surface)
        .expect("its white buffer");
    s.until_at_rest(&mut locker);
    let shown = s.picture_on(DP4, &second);
    assert_eq!([rgb(&shown, LEFT), rgb(&shown, RIGHT)], [WHITE; 2]);
    assert_bars(&shown);

    locker.unlock_session().expect("unlocked");
    s.until_at_rest(&mut locker);
    let shown = s.picture_on(DP4, &second);
    assert_eq!([rgb(&shown, LEFT), rgb(&shown, RIGHT)], [WHITE, BLACK]);
    s.end();
}

/// The source powered off takes the mirror along, and both show the picture again after; a
/// mirror has no power of its own.
#[test]
fn a_mirror_follows_its_sources_power() {
    let env = GpuTestEnv::new("a_mirror_follows_its_sources_power");
    let second = env.second_device();
    let (mut s, _dir) = mirrored();
    let mut client = s.connect();
    let window = s.show_white(&mut client, (0.0, 0.0), (300, 360));
    let refused = s.power_of(OutputSelector::Named("DP-4".into()), false);
    assert!(
        matches!(
            &refused,
            Response::Error {
                code: ErrorCode::Refused,
                ..
            }
        ),
        "{refused:?}"
    );
    s.journal.take();

    let off = s.power_of(OutputSelector::Named("DP-2".into()), false);
    assert_eq!(off, Response::Ok(Value::Null));
    s.iterate(Some(&mut client));
    let turned_off = |s: &Session| {
        let entries = s.journal.entries();
        entries.iter().filter(|e| **e == TtyEntry::TurnOff).count()
    };
    assert_eq!(turned_off(&s), 2, "{:?}", s.journal.entries());
    client
        .fill(window, [0, 0, 255, 255], [0, 0, 300, 360])
        .expect("a red frame");
    for _ in 0..20 {
        s.iterate(Some(&mut client));
    }

    let on = s.power_of(OutputSelector::Named("DP-2".into()), true);
    assert_eq!(on, Response::Ok(Value::Null));
    s.until_at_rest(&mut client);
    assert_eq!(rgb(&s.picture_on(DP4, &second), LEFT), [255, 0, 0]);
    s.end();
}

/// A VT round trip, then a device lost at a submission: the mirror shows its source's picture
/// again after either.
#[test]
fn a_mirror_comes_back_after_a_round_trip_and_a_lost_device() {
    let env = GpuTestEnv::new("a_mirror_comes_back_after_a_round_trip_and_a_lost_device");
    let second = env.second_device();
    let (mut s, _dir) = mirrored();
    let mut client = s.connect();
    let window = s.show_white(&mut client, (0.0, 0.0), (300, 360));

    s.pause();
    client
        .fill(window, [0, 255, 0, 255], [0, 0, 300, 360])
        .expect("a green frame");
    for _ in 0..5 {
        s.iterate(Some(&mut client));
    }
    s.activate();
    s.until_at_rest(&mut client);
    assert_eq!(rgb(&s.picture_on(DP4, &second), LEFT), [0, 255, 0]);
    s.until(&mut client, "the census is compared", |s, _| {
        s.app.session.deadline().is_none()
    });

    inject_loss_at_submission(s.app.runtime.renderer_mut().gpu(), 1);
    let now = s.app.runtime.now();
    let h = s.app.heads.get_mut(DP2).expect("DP-2");
    h.output
        .invalidate_render_state(InvalidateReason::RenderError);
    let decision = h.clock.handle(ClockEvent::Damage, now);
    s.app.apply(DP2, decision);
    s.until(&mut client, "the device is rebuilt", |s, _| {
        s.app.recovery.rebuilds() == 1 && s.app.recovery.deadline().is_none()
    });
    assert!(!s.app.stop.is_stopping(), "{:?}", s.app.stop.reason());
    s.until_at_rest(&mut client);
    let shown = s.picture_on(DP4, &second);
    assert_eq!(rgb(&shown, LEFT), [0, 255, 0]);
    assert_bars(&shown);
    s.end();
}

/// Mirroring begun and ended again and again leaves the census as it was.
#[test]
fn beginning_and_ending_to_mirror_leaves_the_census_at_its_baseline() {
    let _env = GpuTestEnv::new("beginning_and_ending_to_mirror_leaves_the_census_at_its_baseline");
    let dir = outputs("", "position = [600, 0]");
    let mut s = start(&dir);
    let mut client = s.connect();
    s.show_white(&mut client, (0.0, 0.0), (300, 200));
    let mut round = |s: &mut Session| {
        for source in [Some("DP-2"), None] {
            assert_eq!(s.mirror("DP-4", source), Response::Ok(Value::Null));
            s.until_at_rest(&mut client);
        }
        s.until(&mut client, "the globals let go are destroyed", |s, _| {
            s.census().count(OUTPUT_GLOBALS) == 2
        });
    };
    round(&mut s);
    let before = s.census();
    for _ in 0..10 {
        round(&mut s);
    }
    crate::assert_census_eq!(before, s.census());
    s.end();
}
