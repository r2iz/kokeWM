// SPDX-License-Identifier: GPL-3.0-or-later
//! The casts a user points somewhere (ADR-051) go by the title the bar shows, as every capture
//! does: a switchable share turned to the window, and the cast of the virtual monitor it is on.

use koke_dbus::Reply;
use koke_dbus::mutter::{CastId, CastRequest, CastSource, CursorMode};
use koke_pipewire::{Memory, VideoFormat, XRGB8888};

use super::*;
use crate::app::screencast::switchable::{SWITCHABLE, ShareTarget};
use crate::testkit::fake_cast_stream::{FakeCastStreams, FakeStream};

/// The size the virtual monitor's consumer takes.
const VIRTUAL: (u32, u32) = (640, 480);
/// How often the window draws while a cast is looked at.
const DRAWS: usize = 40;

/// A cast and its consumer.
struct Cast {
    stream: FakeStream,
    /// The picture the consumer got last.
    shows: Vec<u8>,
}

impl Cast {
    fn starts(s: &mut Session, streams: &FakeCastStreams, n: u64, source: CastSource) -> Self {
        let (answer, _reply) = Reply::channel();
        let request = CastRequest {
            id: CastId::from_raw(n),
            source,
            cursor: CursorMode::Hidden,
        };
        s.app.runtime.state_mut().start_cast(request, answer);
        let stream = streams.opened().last().expect("a stream").clone();
        stream.ready(1);
        Self {
            stream,
            shows: Vec::new(),
        }
    }

    /// The consumer takes frames of this size, in new buffers.
    fn takes(&self, s: &mut Session, (width, height): (u32, u32)) {
        self.stream.lose_format();
        self.stream.remove_buffers();
        self.stream.take_queued();
        let format = VideoFormat {
            fourcc: XRGB8888,
            width,
            height,
            max_fps: (60, 1),
            memory: Memory::Memfd,
        };
        self.stream.negotiate(format, 4);
        s.app.runtime.state_mut().dispatch_casts();
    }

    fn offered(&self) -> (u32, u32) {
        let offers = self.stream.offers();
        let offer = offers.last().expect("an offer");
        (offer.width, offer.height)
    }

    /// The frames that came since. Their buffers are free again.
    fn frames(&mut self, s: &mut Session) -> Vec<Vec<u8>> {
        s.app.runtime.state_mut().dispatch_casts();
        let frames = self.stream.take_queued().into_iter();
        let frames: Vec<_> = frames
            .map(|frame| self.stream.pixels(frame.buffer).expect("a memfd"))
            .collect();
        self.stream.consume();
        s.app.runtime.state_mut().dispatch_casts();
        if let Some(last) = frames.last() {
            self.shows.clone_from(last);
        }
        frames
    }

    /// What the consumer shows while the window draws, from the last frame made before.
    fn pictures(
        &mut self,
        s: &mut Session,
        client: &mut TestClient,
        window: &Titled,
    ) -> Vec<Vec<u8>> {
        self.frames(s);
        while s.app.runtime.state().cast_frames_are_on_their_way() {
            s.iterate(Some(client));
            self.frames(s);
        }
        let mut pictures = vec![self.shows.clone()];
        for _ in 0..DRAWS {
            let corner = [0, 0, 1, 1];
            client.redraw(window.toplevel, corner).expect("a commit");
            s.iterate(Some(client));
            pictures.extend(self.frames(s));
        }
        pictures
    }
}

fn is_black(picture: &[u8]) -> bool {
    let mut pixels = picture.as_chunks::<4>().0.iter();
    pixels.all(|pixel| pixel[..3] == [0; 3])
}

#[test]
fn a_former_title_is_in_no_cast_pointed_at_its_window() {
    let env = GpuTestEnv::new("a_former_title_is_in_no_cast_pointed_at_its_window");
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start(&env, &[]);
    configure(&mut s, &dir, "");
    let mut client = s.connect();
    let window = Titled::map(&mut s, &mut client, BANK);
    let streams = FakeCastStreams::default();
    let state = s.app.runtime.state_mut();
    state.serve_casts(Box::new(streams.clone()));
    state.allow_virtual_monitors(true);

    let monitor = Cast::starts(&mut s, &streams, 1, CastSource::Virtual);
    monitor.takes(&mut s, VIRTUAL);
    s.until(&mut client, "the virtual monitor comes", |s, _| {
        s.app.runtime.state().outputs.iter().count() > s.app.heads.len()
    });
    let state = s.app.runtime.state_mut();
    let sent = state.send_window(window.id, None, Some("VIRTUAL-1"));
    sent.expect("it goes there");
    let source = CastSource::Window { id: SWITCHABLE };
    let share = Cast::starts(&mut s, &streams, 2, source);
    let first = share.offered();
    share.takes(&mut s, first);
    let state = s.app.runtime.state_mut();
    let turned = state.switch_shares(ShareTarget::Window(window.id));
    turned.expect("switched");
    s.until(&mut client, "the window's size is offered", |_, _| {
        share.offered() != first
    });
    share.takes(&mut s, share.offered());
    settle(&mut s, &mut client);

    let mut casts = [("the share", share), ("the monitor", monitor)];
    let looks =
        |casts: &mut [(&'static str, Cast); 2], s: &mut Session, client: &mut TestClient| {
            (casts.each_mut()).map(|(what, cast)| (*what, cast.pictures(s, client, &window)))
        };
    let of_bank = looks(&mut casts, &mut s, &mut client).map(|(what, pictures)| {
        let last = pictures.last().expect("a picture").clone();
        assert!(!is_black(&last), "{what}: no rule names it");
        last
    });
    // What the consumers have already, no rule takes back.
    for (_, cast) in &mut casts {
        cast.frames(&mut s);
    }
    configure(&mut s, &dir, HIDE_BANK);
    settle(&mut s, &mut client);
    for (what, pictures) in looks(&mut casts, &mut s, &mut client) {
        let black = pictures.iter().all(|picture| is_black(picture));
        assert!(black, "{what}: called what the rule names");
    }

    hold_texts(&mut s, true);
    window.becomes(&mut s, &mut client, NEWS);
    for (what, pictures) in looks(&mut casts, &mut s, &mut client) {
        let black = pictures.iter().all(|picture| is_black(picture));
        assert!(black, "{what}: the bar shows the former title");
    }
    hold_texts(&mut s, false);
    settle(&mut s, &mut client);
    for ((what, pictures), bank) in looks(&mut casts, &mut s, &mut client)
        .into_iter()
        .zip(of_bank)
    {
        let last = pictures.last().expect("a picture");
        assert!(!is_black(last), "{what}: its own title is up");
        assert!(*last != bank, "{what}: the next title");
    }
    for n in [1, 2] {
        s.app.runtime.state_mut().stop_cast(CastId::from_raw(n));
    }
    drop(client);
    s.end();
    env.finish();
}
