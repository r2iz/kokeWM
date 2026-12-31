// SPDX-License-Identifier: GPL-3.0-or-later
//! The switchable share (ADR-051): it starts black, shows what it is switched to and nothing
//! else, never a frame of what it showed before, and goes on in black when that goes.

use koke_pipewire::XRGB2101010;

use super::*;
use crate::app::screencast::switchable::{BLACK_FOR, SWITCHABLE, ShareTarget, SwitchShareError};
use crate::testkit::fixture::OutputSpec;
use crate::testkit::locker::Locker;
use crate::wm::WindowId;

/// The format of the black a switchable share starts with.
const BLACK_FORMAT: VideoFormat = VideoFormat {
    width: 1280,
    height: 720,
    ..FORMAT
};

/// The mode of the second output of `Fixture::two_outputs`, and of the first.
const SECOND_FORMAT: VideoFormat = FORMAT;

/// The switchable share 7 on fake streams, placed and negotiated: black.
fn switchable(fixture: &mut Fixture) -> FakeStream {
    switchable_with(fixture, CursorMode::Embedded)
}

fn switchable_with(fixture: &mut Fixture, cursor: CursorMode) -> FakeStream {
    let source = CastSource::Window { id: SWITCHABLE };
    let (_streams, stream, reply) = start_of(fixture, source, cursor);
    placed(fixture, &stream, reply, BLACK_FORMAT, 4);
    stream
}

/// Every window of the fixture, the oldest first.
fn windows(fixture: &Fixture) -> Vec<WindowId> {
    fixture.state().windows().iter().map(|(id, _)| id).collect()
}

fn switch(fixture: &mut Fixture, to: ShareTarget) {
    fixture.state_mut().switch_shares(to).expect("switched");
}

/// The consumer takes the size last offered, in new buffers.
fn renegotiated(fixture: &mut Fixture, stream: &FakeStream) {
    let offers = stream.offers();
    let offer = offers.last().expect("an offer");
    stream.lose_format();
    stream.remove_buffers();
    let format = VideoFormat {
        width: offer.width,
        height: offer.height,
        ..FORMAT
    };
    stream.negotiate(format, 4);
    assert!(fixture.state_mut().dispatch_casts());
}

/// The share has been black for as long as another size needs.
fn long_black(fixture: &mut Fixture, stream: &FakeStream, drawer: &mut FakeCaptureDrawer) {
    let (contents, _) = iteration(fixture, stream, drawer);
    assert_eq!(contents, [WITHHELD]);
    thread::sleep(BLACK_FOR);
}

/// The consumer is given black, and nothing else, until another size is offered. Returns how
/// many frames it got.
fn black_until_offered(
    fixture: &mut Fixture,
    stream: &FakeStream,
    drawer: &mut FakeCaptureDrawer,
) -> usize {
    let offers = stream.offers().len();
    let mut frames = 0;
    for _ in 0..1000 {
        let (contents, queued) = iteration(fixture, stream, drawer);
        assert!(contents.iter().all(|c| *c == WITHHELD), "{contents:?}");
        frames += queued.len();
        if stream.offers().len() > offers {
            return frames;
        }
    }
    panic!("no other size is offered after {frames} black frames");
}

/// The share shows `to`, of another size than before: once the consumer has black, it takes the
/// new size.
fn turn(
    fixture: &mut Fixture,
    stream: &FakeStream,
    drawer: &mut FakeCaptureDrawer,
    to: ShareTarget,
) {
    let offers = stream.offers().len();
    switch(fixture, to);
    if stream.offers().len() == offers {
        black_until_offered(fixture, stream, drawer);
    }
    renegotiated(fixture, stream);
}

fn offered(stream: &FakeStream) -> (u32, u32) {
    let offers = stream.offers();
    let offer = offers.last().expect("an offer");
    (offer.width, offer.height)
}

/// How many captures output `id`'s next frame would carry.
fn riding(fixture: &mut Fixture, id: crate::input::OutputId) -> usize {
    fixture.state_mut().scene_for(id).captures.len()
}

/// The share is one item more of the portal's list alone, while casts are served and the
/// configuration offers it.
#[test]
fn the_switchable_share_is_listed_for_the_portal_alone() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (_app, _toplevel) = mapped(&mut fixture);
    let listed = |fixture: &Fixture| -> Vec<u64> {
        let windows = fixture.state().portal_windows();
        windows.iter().map(|w| w.id).collect()
    };
    let window = listed(&fixture);
    assert_eq!(window.len(), 1, "no cast can start: {window:?}");

    let streams = FakeCastStreams::default();
    fixture.state_mut().serve_casts(Box::new(streams));
    assert_eq!(listed(&fixture), [window[0], SWITCHABLE]);
    let windows = fixture.state().portal_windows();
    let item = windows.last().expect("the item");
    assert_eq!(item.title, "切り替えられる対象");
    assert!(!item.hidden && !item.focused);
    assert_eq!((item.share_width, item.share_height), (1280, 720));
    assert_eq!(fixture.state().toplevel_list().list().len(), 1);
    assert_eq!(fixture.state().windows().iter().count(), 1);

    let config = crate::config::parse("[capture]\nswitchable_share = false").expect("parsed");
    fixture.state_mut().use_config(config);
    assert_eq!(listed(&fixture), window);
    let (answer, reply) = Reply::channel();
    let source = CastSource::Window { id: SWITCHABLE };
    fixture.state_mut().start_cast(request(9, source), answer);
    assert_eq!(reply.wait_blocking(LONG), Err(ReplyError::Dropped));
}

/// It starts black, whatever has the focus: no window or output is captured for it.
#[test]
fn a_switchable_share_starts_black() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut drawer = FakeCaptureDrawer::new();
    let (mut app, toplevel) = mapped(&mut fixture);
    let stream = switchable(&mut fixture);
    assert_eq!(offered(&stream), (1280, 720));
    let output = fixture.output_id();
    let (contents, queued) = iteration(&mut fixture, &stream, &mut drawer);
    assert_eq!((contents, queued.len()), (vec![WITHHELD], 1));

    for _ in 0..3 {
        app.rewrite(toplevel, [0, 0, 8, 8]).expect("a commit");
        fixture.settle(&mut [&mut app]).expect("settled");
        assert_eq!(riding(&mut fixture, output), 0);
        let (contents, queued) = iteration(&mut fixture, &stream, &mut drawer);
        assert_eq!(
            (contents, queued.len()),
            (vec![], 0),
            "black stays as it is"
        );
    }
    assert_eq!(
        fixture.state().captures_running(),
        1,
        "it is shared all the same"
    );
}

/// Each switch offers the size of what it shows now, and its next frame is of that, drawn
/// whole; nothing keeps the size and the buffers, so that black comes at once.
#[test]
fn a_switch_shows_the_target_and_nothing_else() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut drawer = FakeCaptureDrawer::new();
    let (_app, _toplevel) = mapped(&mut fixture);
    let window = windows(&fixture)[0];
    let outputs = fixture.output_ids();
    let stream = switchable(&mut fixture);
    long_black(&mut fixture, &stream, &mut drawer);

    switch(&mut fixture, ShareTarget::Output(outputs[1]));
    let second = (SECOND_FORMAT.width, SECOND_FORMAT.height);
    assert_eq!(offered(&stream), second);
    assert_eq!(riding(&mut fixture, outputs[1]), 0, "no buffer of its size");
    renegotiated(&mut fixture, &stream);
    assert_eq!(riding(&mut fixture, outputs[0]), 0);
    let (contents, _) = iteration(&mut fixture, &stream, &mut drawer);
    assert_eq!(contents, [""; 0], "drawn with the output's frame");
    drawer.frame(EncodeDamage::Full);
    let captures = fixture.state_mut().scene_for(outputs[1]).captures;
    assert_eq!(captures.len(), 1);
    assert!(captures[0].cursor, "embedded, as asked");
    drawer.draw(captures);
    drawer.complete();
    fixture.state_mut().refresh_published();
    assert_eq!(stream.take_queued().len(), 1);
    consume(&mut fixture, &stream);

    turn(
        &mut fixture,
        &stream,
        &mut drawer,
        ShareTarget::Window(window),
    );
    let scaled = offered(&stream);
    assert!(scaled == (64, 48) || scaled == (96, 72), "{scaled:?}");
    assert_eq!(riding(&mut fixture, outputs[1]), 0);
    let (contents, queued) = iteration(&mut fixture, &stream, &mut drawer);
    assert_eq!((contents, queued.len()), (vec![WINDOW], 1));

    let offers = stream.offers().len();
    switch(&mut fixture, ShareTarget::Nothing);
    assert_eq!(stream.offers().len(), offers, "nothing is negotiated");
    let (contents, queued) = iteration(&mut fixture, &stream, &mut drawer);
    assert_eq!((contents, queued.len()), (vec![WITHHELD], 1));
    let whole = [(0, 0, scaled.0, scaled.1)];
    assert_eq!(queued[0].meta.damage, whole);
    fixture.state_mut().stop_cast(CastId::from_raw(7));
    assert!(stream.dropped());
}

/// Two windows of one size: the switch keeps the buffers, each of which is drawn whole.
#[test]
fn a_switch_between_windows_of_a_size_draws_every_buffer_whole() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut drawer = FakeCaptureDrawer::new();
    let (_one, _) = mapped(&mut fixture);
    let (_two, _) = mapped(&mut fixture);
    let [first, second] = windows(&fixture)[..] else {
        panic!("two windows");
    };
    let stream = switchable(&mut fixture);
    turn(
        &mut fixture,
        &stream,
        &mut drawer,
        ShareTarget::Window(first),
    );
    let mut buffers = std::collections::BTreeSet::new();
    for _ in 0..4 {
        fixture.state_mut().capture_changed();
        next_deadline();
        draw_offscreens(&mut fixture, &mut drawer, true);
        drawer.complete();
        fixture.state_mut().refresh_published();
        buffers.extend(stream.take_queued().iter().map(|f| f.buffer.get()));
    }
    consume(&mut fixture, &stream);
    assert_eq!(buffers.len(), 4, "each buffer shows the first window");
    let offers = stream.offers().len();

    switch(&mut fixture, ShareTarget::Window(second));
    assert_eq!(stream.offers().len(), offers);
    for nth in 0..4 {
        next_deadline();
        let jobs = fixture.state_mut().offscreen_captures(&mut |_, _, _| false);
        let [job] = &jobs[..] else {
            panic!("a frame: {nth}");
        };
        let [capture] = &job.captures[..] else {
            panic!("a capture: {nth}");
        };
        assert_eq!(capture.since, None, "drawn whole: {nth}");
        assert!(capture.force || nth > 0);
        drawer.frame(EncodeDamage::Full);
        let captures = jobs.into_iter().flat_map(|job| job.captures).collect();
        assert_eq!(drawer.draw(captures), 1);
        drawer.complete();
        fixture.state_mut().refresh_published();
        let queued = stream.take_queued();
        assert_eq!(queued.len(), 1);
        assert!(buffers.remove(&queued[0].buffer.get()), "another buffer");
        fixture.state_mut().capture_changed();
    }
}

/// How far a frame came when the share is switched.
#[derive(Copy, Clone, Debug)]
enum Stage {
    /// Asked for, not drawn: the renderer answers it after the switch.
    Riding,
    /// Drawn, not completed.
    Drawn,
    /// Completed, which nothing noticed yet.
    Completed,
}

/// What of the three kinds of targets the share shows.
#[derive(Copy, Clone, Debug, PartialEq)]
enum Shown {
    Nothing,
    Window,
    Output,
}

/// A frame of what the share showed before the switch, on its way to the consumer then, never
/// reaches it (but for black): whatever it showed, whatever it shows now, asked for or drawn.
#[test]
fn a_frame_on_its_way_at_the_switch_is_not_queued() {
    use Shown::{Nothing, Output, Window};
    for stage in [Stage::Riding, Stage::Drawn, Stage::Completed] {
        for (from, to) in [
            (Output, Window),
            (Output, Nothing),
            (Window, Output),
            (Window, Nothing),
            (Nothing, Window),
            (Nothing, Output),
        ] {
            let what = format!("{stage:?}: {from:?} to {to:?}");
            let mut fixture = Fixture::new().expect("a fixture");
            let mut drawer = FakeCaptureDrawer::new();
            let (_app, _toplevel) = mapped(&mut fixture);
            let window = windows(&fixture)[0];
            let output = fixture.output_id();
            let target = |shown| match shown {
                Nothing => ShareTarget::Nothing,
                Window => ShareTarget::Window(window),
                Output => ShareTarget::Output(output),
            };
            let stream = switchable(&mut fixture);
            if from != Nothing {
                turn(&mut fixture, &stream, &mut drawer, target(from));
            }
            let captures = match from {
                Output => {
                    drawer.frame(EncodeDamage::Full);
                    fixture.state_mut().scene_for(output).captures
                }
                Nothing | Window => (fixture
                    .state_mut()
                    .offscreen_captures(&mut |_, _, _| false)
                    .into_iter())
                .flat_map(|job| job.captures)
                .collect(),
            };
            assert_eq!(captures.len(), 1, "{what}");
            let late = match stage {
                Stage::Riding => Some(captures),
                Stage::Drawn => {
                    assert_eq!(drawer.draw(captures), 1, "{what}");
                    None
                }
                Stage::Completed => {
                    assert_eq!(drawer.draw(captures), 1, "{what}");
                    drawer.complete();
                    None
                }
            };

            switch(&mut fixture, target(to));
            if let Some(late) = late {
                drawer.draw(late);
            }
            drawer.complete();
            fixture.state_mut().refresh_published();
            if from == Nothing {
                // Its black is the black that comes first.
                assert_eq!(stream.take_queued().len(), 1, "{what}");
                consume(&mut fixture, &stream);
            } else {
                assert_eq!(stream.take_queued(), [], "{what}");
                assert_eq!(drawer.held(), 0, "{what}: nothing holds what was drawn");
            }

            if to != Nothing {
                black_until_offered(&mut fixture, &stream, &mut drawer);
                renegotiated(&mut fixture, &stream);
            }
            let mut queued = 0;
            for _ in 0..8 {
                fixture.state_mut().capture_changed();
                if to == Output {
                    next_deadline();
                    assert_eq!(frame(&mut fixture, &mut drawer, true, true), 1, "{what}");
                    queued += stream.take_queued().len();
                    consume(&mut fixture, &stream);
                } else if to == Window {
                    let (contents, frames) = iteration(&mut fixture, &stream, &mut drawer);
                    assert_eq!(contents, [WINDOW], "{what}");
                    queued += frames.len();
                } else if queued == 0 {
                    let (contents, frames) = iteration(&mut fixture, &stream, &mut drawer);
                    assert_eq!(contents, [WITHHELD], "{what}");
                    queued += 8 * frames.len();
                }
            }
            assert_eq!(queued, 8, "{what}: every buffer comes around");
        }
    }
}

/// The share `stream` shows the window, whose frames fill each of its buffers while the consumer
/// is paused: it has got none of them.
fn paused_on(fixture: &mut Fixture, stream: &FakeStream, drawer: &mut FakeCaptureDrawer) {
    stream.pause();
    for _ in 0..4 {
        fixture.state_mut().capture_changed();
        next_deadline();
        assert_eq!(draw_offscreens(fixture, drawer, true).len(), 1);
        drawer.complete();
        fixture.state_mut().refresh_published();
    }
    assert_eq!(stream.take_queued(), []);
}

/// What hides a cast's contents.
type Hides<'a> = &'a dyn Fn(&mut Fixture, &mut Locker);

/// The frames a paused consumer has not got wait in its stream: neither a switch, nor the lock,
/// nor another rule leaves them to it.
#[test]
fn the_frames_a_paused_consumer_has_not_got_are_taken_back() {
    let clear = |fixture: &mut Fixture, _: &mut Locker| switch(fixture, ShareTarget::Nothing);
    let lock = |fixture: &mut Fixture, locker: &mut Locker| {
        locker.lock(fixture);
        locker.hold(fixture);
    };
    let hide = |fixture: &mut Fixture, _: &mut Locker| {
        let hiding = "[[capture.hide]]\napp_id = \"*\"\n";
        let config = crate::config::parse(hiding).expect("a configuration");
        fixture.state_mut().use_config(config);
        fixture.state_mut().capture_rules_changed();
    };
    let ways: [(&str, Hides); 3] = [("cleared", &clear), ("locked", &lock), ("hidden", &hide)];
    for (what, hidden) in ways {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut drawer = FakeCaptureDrawer::new();
        let mut locker = Locker::connect(&mut fixture);
        let (mut app, toplevel) = mapped(&mut fixture);
        app.set_app_id(toplevel, "bank").expect("an id");
        fixture.settle(&mut [&mut app]).expect("settled");
        let window = ShareTarget::Window(windows(&fixture)[0]);
        let stream = switchable(&mut fixture);
        turn(&mut fixture, &stream, &mut drawer, window);
        paused_on(&mut fixture, &stream, &mut drawer);

        hidden(&mut fixture, &mut locker);
        assert!(fixture.state_mut().dispatch_casts());
        next_deadline();
        assert_eq!(draw_offscreens(&mut fixture, &mut drawer, true), []);
        renegotiated(&mut fixture, &stream);
        let (contents, _) = iteration(&mut fixture, &stream, &mut drawer);
        assert_eq!(contents, [WITHHELD], "{what}");
        stream.resume();
        assert_eq!(stream.take_queued().len(), 1, "{what}: the black alone");
    }
}

/// A consumer goes on showing its last frame while it negotiates another size: it has black by
/// then, also if the share turns on before the black came.
#[test]
fn the_consumer_has_black_before_another_size_is_offered() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut drawer = FakeCaptureDrawer::new();
    let (_app, _toplevel) = mapped(&mut fixture);
    let window = ShareTarget::Window(windows(&fixture)[0]);
    let output = ShareTarget::Output(fixture.output_id());
    let stream = switchable(&mut fixture);
    for cleared in [false, true] {
        turn(&mut fixture, &stream, &mut drawer, window);
        let (contents, _) = iteration(&mut fixture, &stream, &mut drawer);
        assert_eq!(contents, [WINDOW]);

        let offers = stream.offers().len();
        if cleared {
            switch(&mut fixture, ShareTarget::Nothing);
        }
        switch(&mut fixture, output);
        assert_eq!(fixture.state().switchable_shares(), [output]);
        assert_eq!(stream.offers().len(), offers);
        let since = MonotonicClock.now();
        let frames = black_until_offered(&mut fixture, &stream, &mut drawer);
        let black = MonotonicClock.now().saturating_duration_since(since);
        assert!(black >= BLACK_FOR, "one that is slow has it too");
        assert!(frames > 1, "a frame alone may be dropped");
        assert_eq!(offered(&stream), (FORMAT.width, FORMAT.height));
        renegotiated(&mut fixture, &stream);
        assert_eq!(frame(&mut fixture, &mut drawer, true, true), 1);
        stream.take_queued();
        consume(&mut fixture, &stream);
    }

    stream.lose_format();
    stream.remove_buffers();
    assert!(fixture.state_mut().dispatch_casts());
    let offers = stream.offers().len();
    switch(&mut fixture, window);
    assert_eq!(stream.offers().len(), offers + 1, "no frame can come first");

    switch(&mut fixture, output);
    renegotiated(&mut fixture, &stream);
    assert_eq!(frame(&mut fixture, &mut drawer, true, true), 1);
    switch(&mut fixture, window);
    switch(&mut fixture, ShareTarget::Nothing);
    let offers = stream.offers().len();
    let (contents, _) = iteration(&mut fixture, &stream, &mut drawer);
    assert_eq!(contents, [WITHHELD]);
    assert_eq!(stream.offers().len(), offers, "it was cleared meanwhile");
}

/// A black frame that does not reach the consumer (the rules changed meanwhile, the device was
/// lost) is drawn again at once: until then the consumer shows what was there before.
#[test]
fn black_that_did_not_come_is_drawn_again_at_once() {
    for lost in [false, true] {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut drawer = FakeCaptureDrawer::new();
        let (_app, _toplevel) = mapped(&mut fixture);
        let window = ShareTarget::Window(windows(&fixture)[0]);
        let stream = switchable(&mut fixture);
        turn(&mut fixture, &stream, &mut drawer, window);
        iteration(&mut fixture, &stream, &mut drawer);
        switch(&mut fixture, ShareTarget::Nothing);
        assert_eq!(draw_offscreens(&mut fixture, &mut drawer, true).len(), 1);
        fixture.state_mut().refresh_published();
        assert_eq!(stream.take_queued(), []);

        if lost {
            drawer.lose();
            fixture.state_mut().capture_device_lost();
            renegotiated(&mut fixture, &stream);
        } else {
            fixture.state_mut().capture_rules_changed();
        }
        let (contents, queued) = iteration(&mut fixture, &stream, &mut drawer);
        assert_eq!((contents, queued.len()), (vec![WITHHELD], 1), "{lost}");
    }
}

/// So is one that is not written, as the consumer began to read the buffer it was to go into.
#[test]
fn black_that_was_not_written_is_drawn_again_at_once() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut drawer = FakeCaptureDrawer::new();
    let (_app, _toplevel) = mapped(&mut fixture);
    let window = ShareTarget::Window(windows(&fixture)[0]);
    let stream = switchable(&mut fixture);
    turn(&mut fixture, &stream, &mut drawer, window);
    iteration(&mut fixture, &stream, &mut drawer);
    switch(&mut fixture, ShareTarget::Nothing);
    assert_eq!(draw_offscreens(&mut fixture, &mut drawer, true).len(), 1);
    stream.read_late(stream.claimed().expect("it is drawn"));
    drawer.complete();
    fixture.state_mut().refresh_published();
    assert_eq!(stream.take_queued(), []);

    let (contents, queued) = iteration(&mut fixture, &stream, &mut drawer);
    assert_eq!((contents, queued.len()), (vec![WITHHELD], 1));
}

/// What it shows went (the window closed, the output was unplugged): black, and it goes on.
/// Another cast of the window ends as ever.
#[test]
fn a_share_goes_black_when_its_target_goes() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let (handle, notices) = MutterHandle::recording();
    fixture.state_mut().link_portal(handle);
    let mut drawer = FakeCaptureDrawer::new();
    let (app, _toplevel) = mapped(&mut fixture);
    let window = windows(&fixture)[0];
    let stream = switchable(&mut fixture);
    turn(
        &mut fixture,
        &stream,
        &mut drawer,
        ShareTarget::Window(window),
    );
    let (contents, _) = iteration(&mut fixture, &stream, &mut drawer);
    assert_eq!(contents, [WINDOW]);

    fixture.disconnect(app).expect("gone");
    fixture.state_mut().refresh_published();
    let (contents, queued) = iteration(&mut fixture, &stream, &mut drawer);
    assert_eq!((contents, queued.len()), (vec![WITHHELD], 1));

    let second = fixture.output_ids()[1];
    turn(
        &mut fixture,
        &stream,
        &mut drawer,
        ShareTarget::Output(second),
    );
    fixture.remove_output(second);
    fixture.state_mut().refresh_published();
    let (contents, queued) = iteration(&mut fixture, &stream, &mut drawer);
    assert_eq!((contents, queued.len()), (vec![WITHHELD], 1));
    assert!(!stream.dropped());
    assert_eq!(notices.casts_closed(), []);
}

/// Every switchable share follows a switch; one that starts later is black until the next.
/// Other casts are left as they are, and without a switchable one there is nothing to switch.
#[test]
fn the_switchable_shares_switch_together_and_no_other_cast_does() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut drawer = FakeCaptureDrawer::new();
    let (_app, _toplevel) = mapped(&mut fixture);
    let window = windows(&fixture)[0];
    let streams = FakeCastStreams::default();
    fixture.state_mut().serve_casts(Box::new(streams.clone()));
    let start = |fixture: &mut Fixture, id: u64, source: CastSource, format: VideoFormat| {
        let (answer, reply) = Reply::channel();
        fixture.state_mut().start_cast(request(id, source), answer);
        let stream = streams.opened().last().expect("a stream").clone();
        placed(fixture, &stream, reply, format, 4);
        stream
    };
    let _monitor = start(&mut fixture, 1, monitor("fixture-1"), FORMAT);
    let to_window = ShareTarget::Window(window);
    let refused = fixture.state_mut().switch_shares(to_window);
    assert!(matches!(refused, Err(SwitchShareError::NoShare)));

    let item = || CastSource::Window { id: SWITCHABLE };
    let first = start(&mut fixture, 2, item(), BLACK_FORMAT);
    let second = start(&mut fixture, 3, item(), BLACK_FORMAT);
    switch(&mut fixture, to_window);
    let drawn = draw_offscreens(&mut fixture, &mut drawer, true);
    assert_eq!(drawn.len(), 2, "black first");
    drawer.complete();
    fixture.state_mut().refresh_published();
    thread::sleep(BLACK_FOR);
    fixture.state_mut().refresh_published();
    renegotiated(&mut fixture, &first);
    renegotiated(&mut fixture, &second);
    let drawn = draw_offscreens(&mut fixture, &mut drawer, true);
    let contents: Vec<_> = drawn.iter().map(|(_, _, content)| *content).collect();
    assert_eq!(contents, [WINDOW, WINDOW]);
    let output = fixture.output_id();
    assert_eq!(riding(&mut fixture, output), 1, "the monitor's cast");

    let _third = start(&mut fixture, 4, item(), BLACK_FORMAT);
    let drawn = draw_offscreens(&mut fixture, &mut drawer, true);
    assert_eq!(drawn.len(), 1);
    assert_eq!(drawn[0].2, WITHHELD, "the third starts black");
    let shown = fixture.state().switchable_shares();
    assert_eq!(shown, [to_window, to_window, ShareTarget::Nothing]);
}

/// Under the lock a share can be cleared, not turned to something; what it shows is black
/// anyway, and shows again after.
#[test]
fn a_locked_session_only_lets_a_share_be_cleared() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut drawer = FakeCaptureDrawer::new();
    let mut locker = Locker::connect(&mut fixture);
    let (_app, _toplevel) = mapped(&mut fixture);
    let window = ShareTarget::Window(windows(&fixture)[0]);
    let stream = switchable(&mut fixture);
    turn(&mut fixture, &stream, &mut drawer, window);
    let (contents, _) = iteration(&mut fixture, &stream, &mut drawer);
    assert_eq!(contents, [WINDOW]);

    locker.lock(&mut fixture);
    locker.hold(&mut fixture);
    let output = ShareTarget::Output(fixture.output_id());
    for target in [window, output] {
        let refused = fixture.state_mut().switch_shares(target);
        assert!(matches!(refused, Err(SwitchShareError::Locked)));
    }
    let (contents, _) = iteration(&mut fixture, &stream, &mut drawer);
    assert_eq!(contents, [WITHHELD]);
    switch(&mut fixture, ShareTarget::Nothing);
    locker.unlock(&mut fixture);
    let (contents, _) = iteration(&mut fixture, &stream, &mut drawer);
    assert_eq!(contents, [WITHHELD], "cleared");
    assert_eq!(fixture.state().switchable_shares(), [ShareTarget::Nothing]);
}

/// A share turned to a window the rules hide is black, and shows it once they do not.
#[test]
fn a_share_of_a_hidden_window_is_black() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut drawer = FakeCaptureDrawer::new();
    let (mut app, toplevel) = mapped(&mut fixture);
    app.set_title(toplevel, "My Bank").expect("a title");
    fixture.settle(&mut [&mut app]).expect("settled");
    let window = ShareTarget::Window(windows(&fixture)[0]);
    let stream = switchable(&mut fixture);
    let hiding = "[[capture.hide]]\ntitle = \"*Bank*\"\n";
    let config = crate::config::parse(hiding).expect("a configuration");
    fixture.state_mut().use_config(config);
    fixture.state_mut().capture_rules_changed();
    turn(&mut fixture, &stream, &mut drawer, window);
    let (contents, queued) = iteration(&mut fixture, &stream, &mut drawer);
    assert_eq!((contents, queued.len()), (vec![WITHHELD], 1));
}

/// The cursor is told or drawn as the consumer asked, for each target: nothing of it while
/// the share shows nothing or the pointer is elsewhere.
#[test]
fn a_share_tells_the_cursor_over_its_target_alone() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut drawer = FakeCaptureDrawer::new();
    fake_cursor(&mut fixture, 24);
    let (_app, _toplevel) = mapped(&mut fixture);
    let window = windows(&fixture)[0];
    let at = fixture.state().windows().shown_at(window).expect("shown");
    fixture.pointer_at(at.x() + 10.0, at.y() + 10.0);
    let stream = switchable_with(&mut fixture, CursorMode::Metadata);
    let (_, queued) = iteration(&mut fixture, &stream, &mut drawer);
    assert_eq!(queued[0].meta.cursor, Some(CursorMeta::Off), "over black");
    thread::sleep(BLACK_FOR);

    switch(&mut fixture, ShareTarget::Window(window));
    renegotiated(&mut fixture, &stream);
    let (_, queued) = iteration(&mut fixture, &stream, &mut drawer);
    assert!(told(&queued[0]).is_some_and(|(_, _, image)| image.is_some()));

    switch(&mut fixture, ShareTarget::Nothing);
    let (_, queued) = iteration(&mut fixture, &stream, &mut drawer);
    assert_eq!(queued[0].meta.cursor, Some(CursorMeta::Off));
    assert!(stream.offers().iter().all(|offer| offer.cursor));
}

/// From an HDR output to black: the consumer is offered SDR alone at once.
#[test]
fn a_share_of_an_hdr_output_offers_sdr_once_it_shows_nothing() {
    let mut fixture = hdr::hdr_fixture();
    let output = fixture.output_id();
    let hdr = |stream: &FakeStream| {
        let offers = stream.offers();
        let formats = &offers.last().expect("an offer").formats;
        formats.iter().any(|f| f.fourcc == XRGB2101010)
    };
    let mut drawer = FakeCaptureDrawer::new();
    let stream = switchable(&mut fixture);
    assert!(!hdr(&stream));
    long_black(&mut fixture, &stream, &mut drawer);
    switch(&mut fixture, ShareTarget::Output(output));
    assert!(hdr(&stream));
    switch(&mut fixture, ShareTarget::Nothing);
    assert!(!hdr(&stream));
    assert_eq!(offered(&stream), (FORMAT.width, FORMAT.height));
}

/// From an HDR output to another of its size and another refresh: the HDR consumer, whose rate
/// follows the output's, is offered the other's.
#[test]
fn an_hdr_share_takes_the_rate_of_the_output_it_turns_to() {
    let of_a_size = OutputSpec {
        mode: (1280, 800),
        scale: 120,
    };
    let mut fixture = Fixture::with_outputs(&[of_a_size; 2]).expect("a fixture");
    let config = crate::config::parse("[capture]\npipewire_hdr = true").expect("parsed");
    fixture.state_mut().use_config(config);
    let outputs = fixture.output_ids();
    for (id, hz) in outputs.iter().zip([60, 144]) {
        let output = fixture.state().outputs.get(*id).expect("it").output.clone();
        let mode = smithay::output::Mode {
            refresh: hz * 1000,
            size: (1280, 800).into(),
        };
        output.change_current_state(Some(mode), None, None, None);
        let pq = koke_color::ImageDescription::windows_bt2100();
        fixture.state_mut().output_color_presented(*id, pq);
    }
    fixture.state_mut().probe_hdr_casts(|_| true);
    let mut drawer = FakeCaptureDrawer::new();
    let stream = switchable(&mut fixture);
    long_black(&mut fixture, &stream, &mut drawer);
    switch(&mut fixture, ShareTarget::Output(outputs[0]));
    let offer = stream.offers().last().expect("an offer").clone();
    assert_eq!((offer.width, offer.height, offer.max_fps), (1280, 800, 60));
    stream.lose_format();
    stream.remove_buffers();
    let taken = VideoFormat {
        fourcc: XRGB2101010,
        ..FORMAT
    };
    stream.negotiate(taken, 4);
    assert!(fixture.state_mut().dispatch_casts());

    switch(&mut fixture, ShareTarget::Output(outputs[1]));
    let offer = stream.offers().last().expect("an offer").clone();
    assert_eq!((offer.width, offer.height, offer.max_fps), (1280, 800, 144));
}

/// A lost device while black: drawn again on the new one. The census is as it was once the
/// share stops, however often it was switched.
#[test]
fn switches_and_losses_leave_nothing_behind() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (_app, _toplevel) = mapped(&mut fixture);
    let window = windows(&fixture)[0];
    let output = fixture.output_id();
    let base = fixture.census();
    let mut drawer = FakeCaptureDrawer::new();
    let stream = switchable(&mut fixture);
    for nth in 0..30 {
        let target = match nth % 3 {
            0 => ShareTarget::Window(window),
            1 => ShareTarget::Output(output),
            _ => ShareTarget::Nothing,
        };
        if target == ShareTarget::Nothing {
            switch(&mut fixture, target);
            renegotiated(&mut fixture, &stream);
        } else {
            turn(&mut fixture, &stream, &mut drawer, target);
        }
        draw_offscreens(&mut fixture, &mut drawer, true);
        if nth % 2 == 1 {
            drawer.lose();
            fixture.state_mut().capture_device_lost();
        } else {
            drawer.complete();
        }
        fixture.state_mut().refresh_published();
        stream.take_queued();
    }
    let (contents, queued) = iteration(&mut fixture, &stream, &mut drawer);
    assert_eq!((contents, queued.len()), (vec![WITHHELD], 1));
    fixture.state_mut().stop_cast(CastId::from_raw(7));
    fixture.state_mut().refresh_published();
    assert_census_eq!(base, fixture.census());
    assert_eq!(fixture.state().capture_deadline(), None);
}

/// Its stream can neither take back what it showed nor negotiate again: it ends.
#[test]
fn a_share_that_can_keep_nothing_back_ends_at_a_switch() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut drawer = FakeCaptureDrawer::new();
    let (handle, notices) = MutterHandle::recording();
    fixture.state_mut().link_portal(handle);
    let stream = switchable(&mut fixture);
    let output = fixture.output_id();
    long_black(&mut fixture, &stream, &mut drawer);
    turn(
        &mut fixture,
        &stream,
        &mut drawer,
        ShareTarget::Output(output),
    );
    stream.end_instead();
    assert_eq!(notices.casts_closed(), []);

    switch(&mut fixture, ShareTarget::Nothing);
    assert_eq!(notices.casts_closed(), [CastId::from_raw(7)]);
    assert!(stream.dropped());
}
