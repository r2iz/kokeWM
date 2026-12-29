// SPDX-License-Identifier: GPL-3.0-or-later
//! A title a rule hides in the title bar kokeWM draws: the bar shows it until the next one's
//! raster is up, after the client's own contents have changed. No capture shows it meanwhile,
//! while the screen goes on showing it, and the captures show the window again once the bar
//! does. A title the policy wrote: `written`; the casts a user points at the window: `casts`.

mod casts;
mod written;

use super::*;
use crate::app::headless::gpu_tests::losses::{Cube, Midway, Untimed, groups_on_a_row, input};
use crate::app::headless::gpu_tests::shots::{failed, outcome, shoot, spool, written};
use crate::app::headless::gpu_tests::{
    capture_first_toplevel, finish_capture, only_window, white_and_clear,
};
use crate::app::overview::Phase;
use crate::app::overview::open::Opening;
use crate::app::ui::paint::testing::decoration_for;
use crate::input::InputEvent;
use crate::testkit::client::{CaptureFrameState, ClientSubsurface, CursorEvent, DecorationMode};

/// A title [`HIDE_BANK`] hides, and two it does not. The raster of a title drawn once is kept a
/// while, and up at once: what is to wait for one takes a title no bar showed.
const BANK: &str = "Bank";
const NEWS: &str = "News";
const WEATHER: &str = "Weather";
const HIDE_BANK: &str = "[[capture.hide]]\ntitle = \"Bank\"\nfrom = \"captures\"\n";
/// The client's size, wide enough for the title beside the emergency frame's buttons, and where
/// its frame rests, below the captures' badge.
const CLIENT: (i32, i32) = (200, 60);
const FRAME_AT: (i32, i32) = (40, 80);
/// The frame's size, and its title row less the buttons'.
const FRAME: (i32, i32) = (CLIENT.0 + 6, CLIENT.1 + 31);
const TITLE_AT: Place = [FRAME_AT.0 + 3, FRAME_AT.1 + 3, 120, 22];

/// A window titled in kokeWM's own frame, white, at [`FRAME_AT`].
struct Titled {
    toplevel: ClientToplevel,
    id: WindowId,
}

impl Titled {
    fn map(s: &mut Session, client: &mut TestClient, title: &str) -> Self {
        let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
        (client.decorate(toplevel, Some(DecorationMode::Server))).expect("a decoration");
        client.set_title(toplevel, title).expect("a title");
        client.commit(toplevel).expect("the initial commit");
        s.until(client, "the toplevel is configured", |_, c| {
            c.is_configured(toplevel)
        });
        let (width, height) = CLIENT;
        client
            .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
            .expect("the buffer commit");
        client.request_frame(toplevel).expect("a frame request");
        s.until(client, "the window's frame callback is done", |_, c| {
            c.frames_done(toplevel) >= 1
        });
        let id = only_window(s);
        let state = s.app.runtime.state_mut();
        let size = state.windows().rect(id).expect("its frame").size();
        let at = Point::new(f64::from(FRAME_AT.0), f64::from(FRAME_AT.1));
        let frame = Rect::new(at, size).expect("a frame");
        state.apply_effect(Effect::Wm(WmOp::Place(id, frame)));
        settle(s, client);
        Self { toplevel, id }
    }

    /// Its client calls it `title`, and draws nothing.
    fn says(&self, s: &mut Session, client: &mut TestClient, title: &str) {
        client.set_title(self.toplevel, title).expect("a title");
        client.commit(self.toplevel).expect("a commit");
        settle(s, client);
    }

    /// Its client calls it `title`, and draws its contents anew.
    fn becomes(&self, s: &mut Session, client: &mut TestClient, title: &str) {
        client.set_title(self.toplevel, title).expect("a title");
        client
            .fill(self.toplevel, [255; 4], [0, 0, CLIENT.0, CLIENT.1])
            .expect("new contents");
        settle(s, client);
    }
}

/// The text worker's answers wait, or come again.
fn hold_texts(s: &mut Session, held: bool) {
    let paint = &mut s.app.runtime.state_mut().ui_paint;
    paint.service_mut().hold_answers(held);
}

/// The outputs show what the client committed, and the texts that are not held.
fn settle(s: &mut Session, client: &mut TestClient) {
    let said = client.sync();
    s.until(client, "the client is heard", |_, c| c.is_synced(said));
    // The title's shape comes first, then the raster of the frame laid out with it.
    let mut quiet = 0;
    s.until(client, "the outputs settle", |s, _| {
        let state = s.app.runtime.state();
        let still = state.ui_paint.service().idle()
            && state.ui_paint.texts().usage().uploading == 0
            && !state.redraw_pending()
            && s.settled();
        quiet = if still { quiet + 1 } else { 0 };
        quiet > 3
    });
}

/// What a capture of the first output begun now shows: a new session's first frame comes
/// whether anything changed or not.
fn shared(s: &mut Session, client: &mut TestClient) -> Vec<u8> {
    let capture = capture_output(s, client);
    let pixels = captured(s, client, capture);
    client.destroy_capture(capture);
    settle(s, client);
    pixels
}

/// The title row of the screen.
fn title_row(s: &mut Session, second: &koke_gpu::testing::SecondDevice) -> Vec<[u8; 3]> {
    let screen = s.screen(0, second);
    within(TITLE_AT)
        .map(|(x, y)| bgr(&screen, (x as usize, y as usize)))
        .collect()
}

fn assert_black(pixels: &[u8], when: &str) {
    for at in within([0, 0, OUTPUT.0, OUTPUT.1]) {
        assert_eq!(bgr_of(pixels, at), [0; 3], "{when}: {at:?}");
    }
}

/// `pixels` show the window's frame as the screen does now, its title too.
fn assert_as_on_screen(
    pixels: &[u8],
    s: &mut Session,
    second: &koke_gpu::testing::SecondDevice,
    when: &str,
) {
    let screen = s.screen(0, second);
    for at in within([FRAME_AT.0, FRAME_AT.1, FRAME.0, FRAME.1]) {
        let shown = bgr(&screen, (at.0 as usize, at.1 as usize));
        assert_eq!(bgr_of(pixels, at), shown, "{when}: {at:?}");
    }
}

/// An ordinary client's title and contents change together, the raster of its new title later.
#[test]
fn a_former_title_is_in_no_capture_until_the_next_one_is_up() {
    let env = GpuTestEnv::new("a_former_title_is_in_no_capture_until_the_next_one_is_up");
    let second = env.second_device();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start(&env, &[]);
    configure(&mut s, &dir, HIDE_BANK);
    let mut client = s.connect();
    let window = Titled::map(&mut s, &mut client, WEATHER);
    let pixels = shared(&mut s, &mut client);
    assert_as_on_screen(&pixels, &mut s, &second, "no rule names it");
    let weather_row = title_row(&mut s, &second);
    window.becomes(&mut s, &mut client, BANK);
    assert_black(&shared(&mut s, &mut client), "called what the rule names");
    let bank_row = title_row(&mut s, &second);
    assert!(
        weather_row != bank_row,
        "the setup: the bar shows the title"
    );

    hold_texts(&mut s, true);
    window.becomes(&mut s, &mut client, NEWS);
    assert!(
        !s.app
            .runtime
            .state()
            .window_hidden_from(window.id, Audience::Share)
    );
    assert_black(
        &shared(&mut s, &mut client),
        "the bar shows the former title",
    );
    assert!(
        title_row(&mut s, &second) == bank_row,
        "the screen keeps it"
    );

    // A share that goes on is not left black: the next frame it gets shows the window.
    let capture = capture_output(&mut s, &mut client);
    let (pixels, _) = frame_sized(&mut s, &mut client, capture, OUTPUT);
    assert_black(&pixels, "still");
    hold_texts(&mut s, false);
    let (pixels, _) = frame_sized(&mut s, &mut client, capture, OUTPUT);
    settle(&mut s, &mut client);
    assert!(title_row(&mut s, &second) != bank_row, "the next title");
    assert_as_on_screen(&pixels, &mut s, &second, "its own title is up");
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// A client that draws in a subsurface alone never commits its toplevel: the captures go by its
/// title and the bar's all the same.
#[test]
fn a_client_drawing_in_a_subsurface_alone_shows_its_next_title() {
    let env = GpuTestEnv::new("a_client_drawing_in_a_subsurface_alone_shows_its_next_title");
    let second = env.second_device();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start(&env, &[]);
    configure(&mut s, &dir, HIDE_BANK);
    let mut client = s.connect();
    let window = Titled::map(&mut s, &mut client, BANK);
    let sub = client
        .create_subsurface(window.toplevel, (0, 0))
        .expect("a subsurface");
    let draw = |client: &mut TestClient, sub: ClientSubsurface| {
        let (width, height) = CLIENT;
        client
            .attach_subsurface_shm(sub, ShmContents::White { width, height })
            .expect("drawn");
    };
    client.commit(window.toplevel).expect("a commit");
    draw(&mut client, sub);
    settle(&mut s, &mut client);
    assert_black(&shared(&mut s, &mut client), "called what the rule names");
    let bank_row = title_row(&mut s, &second);

    hold_texts(&mut s, true);
    client.set_title(window.toplevel, NEWS).expect("a title");
    draw(&mut client, sub);
    settle(&mut s, &mut client);
    assert_black(
        &shared(&mut s, &mut client),
        "the bar shows the former title",
    );
    hold_texts(&mut s, false);
    settle(&mut s, &mut client);
    assert!(title_row(&mut s, &second) != bank_row, "the next title");
    let pixels = shared(&mut s, &mut client);
    assert_as_on_screen(&pixels, &mut s, &second, "its next title is up");
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// A window that closes while its bar still shows the former title fades out with it.
#[test]
fn a_ghost_goes_by_the_title_its_bar_shows() {
    let env = GpuTestEnv::new("a_ghost_goes_by_the_title_its_bar_shows");
    let second = env.second_device();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start(&env, &[]);
    configure(&mut s, &dir, &[SLOW_FADES, HIDE_BANK].concat());
    let mut client = s.connect();
    let window = Titled::map(&mut s, &mut client, BANK);
    hold_texts(&mut s, true);
    window.becomes(&mut s, &mut client, NEWS);
    s.app.runtime.state_mut().animate_as_configured();
    client.destroy_toplevel(window.toplevel).expect("it goes");
    let inside = (FRAME_AT.0 as usize + 100, FRAME_AT.1 as usize + 60);
    let fades = |s: &mut Session| bgr(&s.screen(0, &second), inside)[0];
    for _ in 0..MAX_ITERATIONS {
        if (1..255).contains(&fades(&mut s)) {
            break;
        }
        s.iterate(Some(&mut client));
    }
    assert_eq!(s.app.runtime.state().fx_under_way().ghosts, 1);

    let capture = capture_output(&mut s, &mut client);
    let pixels = captured(&mut s, &mut client, capture);
    let shown = fades(&mut s);
    assert!((1..255).contains(&shown), "it fades: {shown}");
    assert_black(&pixels, "the ghost's bar shows the former title");
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// How many pixels of the first output's capture are white, or nearly.
fn white(pixels: &[u8]) -> usize {
    within([0, 0, OUTPUT.0, OUTPUT.1])
        .filter(|&at| bgr_of(pixels, at).iter().all(|&c| c > 200))
        .count()
}

/// A declared mode is open on the first output, its pictures drawn.
fn mode_settles(s: &mut Session, client: &mut TestClient) {
    let output = first_output(s);
    s.until(client, "the mode is open, its pictures drawn", |s, _| {
        let state = s.app.runtime.state();
        state.overview_phase() == Phase::Active
            && !state.overview_needs_frame(output)
            && !state.declared_draw_needs_frame(output)
            && s.settled()
    });
}

/// A window's card, drawn while its bar still shows the former title.
#[test]
fn a_card_goes_by_the_title_its_windows_bar_shows() {
    let env = GpuTestEnv::new("a_card_goes_by_the_title_its_windows_bar_shows");
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start(&env, &[]);
    configure(&mut s, &dir, HIDE_BANK);
    let mut client = s.connect();
    let window = Titled::map(&mut s, &mut client, BANK);
    groups_on_a_row(&mut s, &[(window.id, 1)]);
    settle(&mut s, &mut client);
    hold_texts(&mut s, true);
    window.becomes(&mut s, &mut client, NEWS);
    let state = s.app.runtime.state_mut();
    (state.declared_overviews).set_meter(std::rc::Rc::new(Untimed));
    assert!(state.open_declared_by_action("expo", Opening::default()));
    mode_settles(&mut s, &mut client);
    assert_eq!(white(&shared(&mut s, &mut client)), 0, "hidden");
    hold_texts(&mut s, false);
    settle(&mut s, &mut client);
    let shown = white(&shared(&mut s, &mut client));
    assert!(shown > 500, "shown again: {shown}");
    drop(client);
    s.end();
    env.finish();
}

/// A card goes by what counts for the picture it shows now, not as it was drawn: a title that
/// came and went while nothing else changed leaves the picture as it is.
#[test]
fn a_card_shows_again_once_a_title_it_was_drawn_under_is_gone() {
    let env = GpuTestEnv::new("a_card_shows_again_once_a_title_it_was_drawn_under_is_gone");
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start(&env, &[]);
    configure(&mut s, &dir, HIDE_BANK);
    let mut client = s.connect();
    // No bar shows its title.
    let toplevel = s.map_white_window(&mut client);
    let id = only_window(&s);
    let window = Titled { toplevel, id };
    groups_on_a_row(&mut s, &[(id, 1)]);
    window.says(&mut s, &mut client, BANK);
    let state = s.app.runtime.state_mut();
    (state.declared_overviews).set_meter(std::rc::Rc::new(Untimed));
    assert!(state.open_declared_by_action("expo", Opening::default()));
    mode_settles(&mut s, &mut client);
    assert_eq!(white(&shared(&mut s, &mut client)), 0, "called so");
    window.says(&mut s, &mut client, NEWS);
    mode_settles(&mut s, &mut client);
    let shown = white(&shared(&mut s, &mut client));
    // A small window's card.
    assert!(shown > 100, "shown again: {shown}");
    drop(client);
    s.end();
    env.finish();
}

/// A window on a face of the cube beside the one in front, which rests nowhere on the output.
/// Its contents stay those drawn under a title no rule hides: only its bar shows the other.
#[test]
fn a_face_goes_by_the_title_its_windows_bar_shows() {
    let env = GpuTestEnv::new("a_face_goes_by_the_title_its_windows_bar_shows");
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start(&env, &[]);
    configure(&mut s, &dir, HIDE_BANK);
    let mut client = s.connect();
    let window = Titled::map(&mut s, &mut client, NEWS);
    groups_on_a_row(&mut s, &[(window.id, 2)]);
    settle(&mut s, &mut client);
    let state = s.app.runtime.state_mut();
    (state.declared_overviews).set_meter(std::rc::Rc::new(Untimed));
    let mut cube = Cube { time_us: 0 };
    cube.start(&mut s, &mut client);
    // To the one side or the other.
    let turned = [80.0, 240.0].into_iter().any(|x| {
        let to = InputEvent::PointerMotionAbsolute {
            output: first_output(&s),
            at: Point::new(x, 120.0),
            time_us: cube.next_time(),
        };
        input(&mut s, to);
        mode_settles(&mut s, &mut client);
        settle(&mut s, &mut client);
        white(&shared(&mut s, &mut client)) > 500
    });
    assert!(turned, "the setup: its face shows");
    window.says(&mut s, &mut client, BANK);
    mode_settles(&mut s, &mut client);
    assert_eq!(white(&shared(&mut s, &mut client)), 0, "called so");

    hold_texts(&mut s, true);
    window.says(&mut s, &mut client, WEATHER);
    mode_settles(&mut s, &mut client);
    assert_eq!(white(&shared(&mut s, &mut client)), 0, "its bar still is");
    hold_texts(&mut s, false);
    settle(&mut s, &mut client);
    let shown = white(&shared(&mut s, &mut client));
    assert!(shown > 500, "shown again: {shown}");
    drop(client);
    s.end();
    env.finish();
}

/// A share of the window itself shows its frame, bar and all.
#[test]
fn a_windows_own_share_goes_by_the_title_its_bar_shows() {
    let env = GpuTestEnv::new("a_windows_own_share_goes_by_the_title_its_bar_shows");
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    let window = Titled::map(&mut s, &mut client, BANK);
    let capture = capture_first_toplevel(&mut s, &mut client);
    // Its texts are asked for by the first frame that is dressed in them.
    frame_sized(&mut s, &mut client, capture, FRAME);
    settle(&mut s, &mut client);
    let frame = |s: &mut Session, client: &mut TestClient| {
        client
            .fill(window.toplevel, [255; 4], [0, 0, 8, 8])
            .expect("new contents");
        let pixels = frame_sized(s, client, capture, FRAME).0;
        settle(s, client);
        pixels
    };
    let bank = frame(&mut s, &mut client);
    let opaque = |pixels: &[u8]| white_and_clear(pixels).0;
    assert!(opaque(&bank) > 10_000, "the setup: its contents");
    configure(&mut s, &dir, HIDE_BANK);
    let hidden = frame(&mut s, &mut client);
    assert_eq!(opaque(&hidden), 0, "called what the rule names");

    hold_texts(&mut s, true);
    window.becomes(&mut s, &mut client, NEWS);
    let again = capture_first_toplevel(&mut s, &mut client);
    let (pixels, _) = frame_sized(&mut s, &mut client, again, FRAME);
    assert_eq!(opaque(&pixels), 0, "the bar shows the former title");
    client.destroy_capture(again);
    let going_on = client
        .capture_frame(capture, FRAME.0, FRAME.1)
        .expect("a frame");
    settle(&mut s, &mut client);
    let state = client.capture_frame_state(going_on);
    assert_eq!(state, Some(CaptureFrameState::Pending), "black still");
    hold_texts(&mut s, false);
    finish_capture(&mut s, &mut client, going_on);
    let pixels = client.capture_frame_pixels(going_on).expect("the buffer");
    client.destroy_capture_frame(going_on);
    let shown = &pixels[..bank.len()];
    assert!(opaque(shown) > 10_000, "shown with no other change");
    assert!(shown != bank, "its own title is up");
    settle(&mut s, &mut client);
    assert!(shown == frame(&mut s, &mut client), "and stays");
    drop(client);
    s.end();
    env.finish();
}

/// The pointer is over the window as its own share is black for its bar's former title: the share
/// is told of no cursor on it, until it shows the window.
#[test]
fn a_windows_own_share_is_told_no_cursor_while_it_is_black() {
    let env = GpuTestEnv::new("a_windows_own_share_is_told_no_cursor_while_it_is_black");
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    let window = Titled::map(&mut s, &mut client, BANK);
    let capture = capture_first_toplevel(&mut s, &mut client);
    let cursor = client
        .capture_foreign_toplevel_cursor(0)
        .expect("a session");
    let mut moves = 0;
    let mut move_in = |s: &mut Session, client: &mut TestClient| {
        moves += 1;
        let to = InputEvent::PointerMotionAbsolute {
            output: first_output(s),
            at: Point::new(
                f64::from(FRAME_AT.0 + 50 + moves),
                f64::from(FRAME_AT.1 + 50),
            ),
            time_us: 1000 * u64::from(moves.unsigned_abs()),
        };
        input(s, to);
        settle(s, client);
    };
    let opaque = |s: &mut Session, client: &mut TestClient| {
        let begun = capture_first_toplevel(s, client);
        let pixels = frame_sized(s, client, begun, FRAME).0;
        client.destroy_capture(begun);
        settle(s, client);
        white_and_clear(&pixels).0
    };
    let on = |client: &TestClient| client.cursor_capture_told(cursor).expect("told").on;
    // Its texts are asked for by the first frame that is dressed in them.
    frame_sized(&mut s, &mut client, capture, FRAME);
    settle(&mut s, &mut client);
    assert!(opaque(&mut s, &mut client) > 10_000, "the setup");
    move_in(&mut s, &mut client);
    assert!(on(&client), "over the window");

    configure(&mut s, &dir, HIDE_BANK);
    settle(&mut s, &mut client);
    assert_eq!(opaque(&mut s, &mut client), 0, "called what the rule names");
    assert!(!on(&client), "called what the rule names");
    hold_texts(&mut s, true);
    let told = |client: &TestClient| {
        let told = client.cursor_capture_told(cursor).expect("told");
        told.events.clone()
    };
    let before = told(&client).len();
    window.becomes(&mut s, &mut client, NEWS);
    for _ in 0..3 {
        move_in(&mut s, &mut client);
        assert!(!on(&client), "its bar shows the former title");
    }
    assert_eq!(opaque(&mut s, &mut client), 0, "black still");
    assert!(!on(&client), "black still");
    let events = &told(&client)[before..];
    assert!(!events.contains(&CursorEvent::Enter), "{events:?}");

    hold_texts(&mut s, false);
    settle(&mut s, &mut client);
    assert!(opaque(&mut s, &mut client) > 10_000, "its own title is up");
    settle(&mut s, &mut client);
    assert!(on(&client), "its own title is up");
    drop(client);
    s.end();
    env.finish();
}

/// A shot of the window waits a while for a decoration of its title, then fails rather than show
/// the former one.
#[test]
fn a_window_shot_shows_no_former_title() {
    let env = GpuTestEnv::new("a_window_shot_shows_no_former_title");
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start(&env, &[]);
    let spool = spool(&mut s);
    configure(&mut s, &dir, HIDE_BANK);
    let mut client = s.connect();
    let window = Titled::map(&mut s, &mut client, NEWS);
    // The next layout is late: the decoration is still the one made for the former title.
    let size = (CLIENT.0 as u32, CLIENT.1 as u32);
    dress(
        &mut s,
        &mut client,
        window.id,
        decoration_for(BANK, None, size),
    );
    let ticket = shoot(&mut s, window.id, true);
    let why = failed(outcome(&mut s, &mut client, &ticket, |_| {}));
    assert!(why.contains("title bar"), "{why}");
    dress(
        &mut s,
        &mut client,
        window.id,
        decoration_for(NEWS, None, size),
    );
    let ticket = shoot(&mut s, window.id, true);
    let shot = written(outcome(&mut s, &mut client, &ticket, |_| {}));
    assert!(shot.dressed && shot.ready);
    drop(client);
    s.end();
    drop(spool);
    env.finish();
}
