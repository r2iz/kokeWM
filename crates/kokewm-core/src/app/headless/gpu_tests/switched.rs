// SPDX-License-Identifier: GPL-3.0-or-later
//! The switchable share on the GPU (ADR-051): every frame its consumer gets after a switch is
//! the new target's picture, pixel for pixel, whatever the share showed before and however far
//! a frame of that had come, in memfds and dmabufs; a hidden window is in none of them, on its
//! own or on its output; under a lock every frame is black.

use koke_dbus::Reply;
use koke_dbus::mutter::{CastId, CastRequest, CastSource, CursorMode};
use koke_geom::Point;
use koke_gpu::testing::{GpuTestEnv, SecondDevice};
use koke_pipewire::{BufferId, Memory, VideoFormat, XRGB8888};

use super::hidden::{HIDE_SECRET, configure, map_secret, place};
use super::locked::{lock, unlock};
use super::losses::first_output;
use super::{MAX_ITERATIONS, Session, WINDOW};
use crate::app::input;
use crate::app::screencast::switchable::{SWITCHABLE, ShareTarget, SwitchShareError};
use crate::input::InputEvent;
use crate::testkit::client::{ClientToplevel, ShmContents, TestClient};
use crate::testkit::fake_cast_stream::{FakeCastStreams, FakeStream};
use crate::testkit::input_codes::BTN_LEFT;
use crate::vk_smithay::testing::read_image;
use crate::wm::WindowId;

const BUFFERS: usize = 4;
/// The first output's mode.
const OUTPUT: (i32, i32) = (320, 240);
/// Where the windows are on the first output: the hidden one lies on the checkered one.
const WHITE_AT: (i32, i32) = (10, 10);
const CHECKER_AT: (i32, i32) = (100, 60);
const SECRET_AT: (i32, i32) = (130, 80);

/// What the share is switched to.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Shown {
    Nothing,
    White,
    Checker,
    /// The window the rules hide.
    Secret,
    /// The output with all three windows.
    Output,
}

impl Shown {
    const ALL: [Self; 5] = [
        Self::Nothing,
        Self::White,
        Self::Checker,
        Self::Secret,
        Self::Output,
    ];

    /// The size of its picture; black is in any.
    fn size(self) -> Option<(i32, i32)> {
        match self {
            Self::Nothing => None,
            Self::White | Self::Checker | Self::Secret => Some(WINDOW),
            Self::Output => Some(OUTPUT),
        }
    }

    /// Whether its picture is black, which nothing changes: no frame of it comes after its first
    /// (but for the scheduler's resends).
    fn is_black(self) -> bool {
        matches!(self, Self::Nothing | Self::Secret)
    }

    /// The color of pixel (`x`, `y`) of its picture.
    fn at(self, (x, y): (i32, i32)) -> u8 {
        let within = |(l, t): (i32, i32)| {
            let inside = (l..l + WINDOW.0).contains(&x) && (t..t + WINDOW.1).contains(&y);
            inside.then_some((x - l, y - t))
        };
        match self {
            Self::Nothing | Self::Secret => 0,
            Self::White => 255,
            Self::Checker => [255, 0][((x + y) % 2) as usize],
            Self::Output if within(SECRET_AT).is_some() => 0,
            Self::Output => match (within(CHECKER_AT), within(WHITE_AT)) {
                (Some(at), _) => Self::Checker.at(at),
                (None, Some(_)) => 255,
                (None, None) => 0,
            },
        }
    }
}

/// The share 1, its consumer, and what the test sees of it.
struct Share<'a> {
    stream: FakeStream,
    /// The buffers are dmabufs this reads; `None`: memfds.
    reader: Option<&'a SecondDevice>,
    /// The offers taken so far.
    taken: usize,
    /// The windows that draw the same picture again and again.
    drawing: [ClientToplevel; 2],
}

impl Share<'_> {
    /// The size the consumer took last.
    fn size(&self) -> (i32, i32) {
        let offers = self.stream.offers();
        let offer = &offers[self.taken - 1];
        (offer.width.cast_signed(), offer.height.cast_signed())
    }

    /// The consumer takes the last offer, if it has not, in new buffers.
    fn negotiate(&mut self, s: &mut Session) {
        let offers = self.stream.offers();
        if offers.len() == self.taken {
            return;
        }
        self.taken = offers.len();
        let offer = offers.last().expect("an offer");
        let format = offer.formats.iter().find(|f| f.fourcc == XRGB8888);
        let modifiers = &format.expect("the format").modifiers;
        let memory = match self.reader {
            None => Memory::Memfd,
            Some(_) => Memory::Dmabuf {
                modifier: *modifiers.first().expect("a modifier"),
            },
        };
        self.stream.lose_format();
        self.stream.remove_buffers();
        self.stream.negotiate(
            VideoFormat {
                fourcc: XRGB8888,
                width: offer.width,
                height: offer.height,
                max_fps: (60, 1),
                memory,
            },
            BUFFERS,
        );
        s.app.runtime.state_mut().dispatch_casts();
    }

    fn pixels(&self, buffer: BufferId) -> Vec<u8> {
        match self.reader {
            None => self.stream.pixels(buffer).expect("a memfd"),
            Some(second) => {
                read_image(second, &self.stream.dmabuf(buffer).expect("a dmabuf")).bytes
            }
        }
    }

    /// The share goes over to `shown`: if that is of another size, the consumer takes it once it
    /// is offered, and gets black, if anything, until then. Returns how many frames it got.
    fn turns(
        &mut self,
        s: &mut Session,
        client: &mut TestClient,
        shown: Shown,
        what: &str,
    ) -> usize {
        if shown.size().is_none_or(|size| size == self.size()) {
            return 0;
        }
        let mut frames = 0;
        for _ in 0..MAX_ITERATIONS {
            s.app.runtime.state_mut().dispatch_casts();
            for frame in self.stream.take_queued() {
                self.assert_picture(&self.pixels(frame.buffer), Shown::Nothing, what);
                frames += 1;
            }
            self.stream.consume();
            if self.stream.offers().len() > self.taken {
                self.negotiate(s);
                return frames;
            }
            s.iterate(Some(client));
        }
        panic!("{what}: no other size within {MAX_ITERATIONS} iterations");
    }

    /// Every window the consumer can see draws its picture again.
    fn redraw(&self, client: &mut TestClient) {
        for toplevel in self.drawing {
            let all = [0, 0, WINDOW.0, WINDOW.1];
            client.redraw(toplevel, all).expect("a commit");
        }
    }

    /// The next `count` frames are `shown`'s picture; the consumer holds them until all came.
    fn shows(
        &self,
        s: &mut Session,
        client: &mut TestClient,
        shown: Shown,
        count: usize,
        what: &str,
    ) {
        self.stream.consume();
        let mut frames = 0;
        for _ in 0..MAX_ITERATIONS {
            self.redraw(client);
            s.app.runtime.state_mut().dispatch_casts();
            for frame in self.stream.take_queued() {
                self.assert_picture(&self.pixels(frame.buffer), shown, what);
                frames += 1;
            }
            if frames >= count {
                return;
            }
            s.iterate(Some(client));
        }
        panic!("{what}: {frames} frames within {MAX_ITERATIONS} iterations");
    }

    /// The share has a frame that its consumer has not got: asked for, or drawn.
    fn one_is_on_its_way(&self, s: &mut Session, client: &mut TestClient, shown: Shown) {
        for _ in 0..MAX_ITERATIONS {
            self.stream.take_queued();
            self.stream.consume();
            s.app.runtime.state_mut().dispatch_casts();
            self.redraw(client);
            s.iterate(Some(client));
            if s.app.runtime.state().cast_frames_are_on_their_way() {
                self.stream.take_queued();
                return;
            }
        }
        panic!("{shown:?}: every frame was queued at once");
    }

    fn assert_picture(&self, pixels: &[u8], shown: Shown, what: &str) {
        let (width, height) = self.size();
        assert_eq!(pixels.len(), (width * height * 4) as usize, "{what}");
        for (i, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
            let i = i32::try_from(i).expect("a small picture");
            let at = (i % width, i / width);
            assert_eq!(pixel[..3], [shown.at(at); 3], "{what}: {at:?}");
        }
    }
}

/// The three windows, `hiding` the secret one, and the share, black.
struct Desk {
    drawing: [ClientToplevel; 2],
    white: WindowId,
    checker: WindowId,
    secret: WindowId,
}

impl Desk {
    fn lay(s: &mut Session, client: &mut TestClient, dir: &tempfile::TempDir) -> Self {
        configure(s, dir, HIDE_SECRET);
        let first = s.map_white_window(client);
        let white = place(s, client, WHITE_AT);
        let toplevel = s.map_white_window(client);
        let checker = place(s, client, CHECKER_AT);
        let (width, height) = WINDOW;
        client
            .attach_shm(toplevel, ShmContents::Checker { width, height })
            .expect("a buffer");
        let drawn = client.sync();
        s.until(client, "the checker shows", |s, c| {
            c.is_synced(drawn) && s.settled()
        });
        map_secret(s, client, SECRET_AT);
        let secret = s.app.runtime.state().windows().focus().expect("a window");
        Self {
            drawing: [first, toplevel],
            white,
            checker,
            secret,
        }
    }

    fn target(&self, s: &Session, shown: Shown) -> ShareTarget {
        match shown {
            Shown::Nothing => ShareTarget::Nothing,
            Shown::White => ShareTarget::Window(self.white),
            Shown::Checker => ShareTarget::Window(self.checker),
            Shown::Secret => ShareTarget::Window(self.secret),
            Shown::Output => ShareTarget::Output(s.app.heads[0].id),
        }
    }
}

/// The share 1 started, its first frame black.
fn started<'a>(
    s: &mut Session,
    client: &mut TestClient,
    desk: &Desk,
    reader: Option<&'a SecondDevice>,
) -> Share<'a> {
    started_with(s, client, desk.drawing, (reader, CursorMode::Hidden))
}

/// As [`started`], with the windows `drawing` and the cursor shown as told.
fn started_with<'a>(
    s: &mut Session,
    client: &mut TestClient,
    drawing: [ClientToplevel; 2],
    (reader, cursor): (Option<&'a SecondDevice>, CursorMode),
) -> Share<'a> {
    let streams = FakeCastStreams::default();
    let state = s.app.runtime.state_mut();
    state.serve_casts(Box::new(streams.clone()));
    let (answer, _reply) = Reply::channel();
    let request = CastRequest {
        id: CastId::from_raw(1),
        source: CastSource::Window { id: SWITCHABLE },
        cursor,
    };
    state.start_cast(request, answer);
    let stream = streams.opened()[0].clone();
    stream.ready(1);
    let mut share = Share {
        stream,
        reader,
        taken: 0,
        drawing,
    };
    share.negotiate(s);
    assert_eq!(share.size(), (1280, 720));
    share.shows(s, client, Shown::Nothing, 1, "from the start");
    share
}

/// Every pair of targets one after the other, a frame of the former one asked for or drawn when
/// the share is switched.
fn switched_through_every_pair(name: &str, dmabufs: bool) {
    let env = GpuTestEnv::new(name);
    let second = env.second_device();
    let dir = tempfile::tempdir().expect("a directory");
    // A frame is long enough on the GPU for the share to be switched meanwhile.
    let mut s = Session::start(&env, &["--debug-gpu-delay", "4"]);
    let mut client = s.connect();
    let desk = Desk::lay(&mut s, &mut client, &dir);
    let mut share = started(&mut s, &mut client, &desk, dmabufs.then_some(&second));

    let pairs = Shown::ALL.into_iter().flat_map(|from| {
        let others = Shown::ALL.into_iter().filter(move |to| *to != from);
        others.map(move |to| (from, to))
    });
    let mut now = Shown::Nothing;
    for (from, to) in pairs {
        for shown in [from, to] {
            if shown == now {
                continue;
            }
            if !now.is_black() {
                share.one_is_on_its_way(&mut s, &mut client, now);
            }
            let target = desk.target(&s, shown);
            let state = s.app.runtime.state_mut();
            state.switch_shares(target).expect("switched");
            let what = format!("{now:?} to {shown:?}");
            let resized = shown.size().is_some_and(|size| size != share.size());
            let black = share.turns(&mut s, &mut client, shown, &what);
            assert!(resized || black == 0, "{what}: {black} black");
            // From nothing, the share may have been black for long enough.
            let blanked = resized && now != Shown::Nothing;
            assert!(!blanked || black > 1, "{what}: {black} black");
            let frames = if shown.is_black() { 1 } else { BUFFERS };
            share.shows(&mut s, &mut client, shown, frames, &what);
            now = shown;
        }
    }
    s.app.runtime.state_mut().stop_cast(CastId::from_raw(1));
    drop(share);
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

#[test]
fn every_frame_after_a_switch_is_its_target_alone_in_memfds() {
    let name = "every_frame_after_a_switch_is_its_target_alone_in_memfds";
    switched_through_every_pair(name, false);
}

#[test]
fn every_frame_after_a_switch_is_its_target_alone_in_dmabufs() {
    let name = "every_frame_after_a_switch_is_its_target_alone_in_dmabufs";
    switched_through_every_pair(name, true);
}

/// Whatever a share shows is black while the session is locked, and it is switched to nothing
/// else until the unlock.
#[test]
fn a_switchable_share_is_black_while_the_session_is_locked() {
    let env = GpuTestEnv::new("a_switchable_share_is_black_while_the_session_is_locked");
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    let desk = Desk::lay(&mut s, &mut client, &dir);
    let mut share = started(&mut s, &mut client, &desk, None);
    let mut locker = s.connect();
    for shown in [Shown::White, Shown::Output] {
        let what = format!("{shown:?}");
        let target = desk.target(&s, shown);
        let state = s.app.runtime.state_mut();
        state.switch_shares(target).expect("switched");
        share.turns(&mut s, &mut client, shown, &what);
        share.shows(&mut s, &mut client, shown, BUFFERS, &what);

        lock(&mut s, &mut locker);
        share.stream.take_queued();
        let other = desk.target(&s, Shown::Checker);
        let refused = s.app.runtime.state_mut().switch_shares(other);
        assert_eq!(refused, Err(SwitchShareError::Locked));
        // Nothing changes the lock's picture: its first frame, and the scheduler's resend.
        share.shows(&mut s, &mut client, Shown::Nothing, 2, &what);

        unlock(&mut s, &mut locker);
        share.stream.take_queued();
        share.shows(&mut s, &mut client, shown, BUFFERS, &what);
    }
    s.app.runtime.state_mut().stop_cast(CastId::from_raw(1));
    drop(share);
    drop((client, locker));
    s.end();
    env.finish();
}

/// An icon dragged out of a window before a rule hides that is in no frame of a share turned to
/// its output, which shows both; without the rule the share shows both too.
#[test]
fn a_rule_saved_during_a_drag_hides_its_icon_from_a_share_turned_to_the_output() {
    const PLACE: (i32, i32) = (10, 10);
    const WINDOW_COLOR: [u8; 3] = [0x20, 0xd0, 0x30];
    const ICON_COLOR: [u8; 3] = [0xc0, 0x20, 0x90];
    let opaque = |[b, g, r]: [u8; 3]| [b, g, r, 0xff];
    let env = GpuTestEnv::new("a_rule_saved_during_a_drag_hides_its_icon_from_a_share");
    let second = env.second_device();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start(&env, &[]);
    configure(&mut s, &dir, "");
    let mut client = s.connect();
    client.create_data_device().expect("a data device");
    let toplevel = map_secret(&mut s, &mut client, PLACE);
    let all = [0, 0, WINDOW.0, WINDOW.1];
    let painted = client.fill(toplevel, opaque(WINDOW_COLOR), all);
    painted.expect("the window's color");

    let output = first_output(&s);
    let point = |s: &mut Session, x: f64, y: f64| {
        let event = InputEvent::PointerMotionAbsolute {
            output,
            at: Point::new(x, y),
            time_us: 1,
        };
        input::handle(s.app.runtime.state_mut(), event);
    };
    let told = |s: &mut Session, client: &mut TestClient| {
        let told = client.sync();
        s.until(client, "the client is told", |_, c| c.is_synced(told));
    };
    point(&mut s, 20.0, 20.0);
    let press = InputEvent::PointerButton {
        button: BTN_LEFT,
        pressed: true,
        time_us: 2,
    };
    input::handle(s.app.runtime.state_mut(), press);
    told(&mut s, &mut client);
    client
        .start_drag(toplevel, "text/plain", b"secret", true)
        .expect("a drag");
    client.fill_drag_icon(opaque(ICON_COLOR)).expect("an icon");
    told(&mut s, &mut client);
    point(&mut s, 200.0, 120.0);

    let drawing = [toplevel; 2];
    let casting = (None, CursorMode::Embedded);
    let mut share = started_with(&mut s, &mut client, drawing, casting);
    configure(&mut s, &dir, HIDE_SECRET);
    let state = s.app.runtime.state_mut();
    let turned = state.switch_shares(ShareTarget::Output(output));
    turned.expect("switched");
    share.turns(&mut s, &mut client, Shown::Output, "to the output");

    let shows = |pixels: &[u8], color: [u8; 3]| {
        let pixels = pixels.as_chunks::<4>().0.iter();
        pixels.filter(|pixel| pixel[..3] == color).count()
    };
    let both = [WINDOW_COLOR, ICON_COLOR];
    // The frames to come, each with how much of it shows the window and the icon.
    let next = |s: &mut Session, client: &mut TestClient| {
        for _ in 0..MAX_ITERATIONS {
            share.redraw(client);
            s.app.runtime.state_mut().dispatch_casts();
            let frame = share.stream.take_queued().pop();
            share.stream.consume();
            if let Some(frame) = frame {
                let pixels = share.pixels(frame.buffer);
                return both.map(|color| shows(&pixels, color));
            }
            s.iterate(Some(client));
        }
        panic!("no frame within {MAX_ITERATIONS} iterations");
    };
    for n in 0..2 * BUFFERS {
        assert_eq!(next(&mut s, &mut client), [0, 0], "frame {n}");
    }
    let screen = s.screen(0, &second);
    for color in both {
        assert!(
            shows(&screen.bytes, color) > 0,
            "the output shows {color:?}"
        );
    }

    configure(&mut s, &dir, "");
    let shown = (0..MAX_ITERATIONS).any(|_| {
        let [window, icon] = next(&mut s, &mut client);
        window > 0 && icon > 0
    });
    assert!(shown, "nothing hides them any more");
    s.app.runtime.state_mut().stop_cast(CastId::from_raw(1));
    drop(share);
    drop(client);
    s.end();
    drop(second);
    env.finish();
}
