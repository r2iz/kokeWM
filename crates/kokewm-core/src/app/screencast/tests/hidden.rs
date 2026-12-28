// SPDX-License-Identifier: GPL-3.0-or-later
//! What the rules of `[[capture.hide]]` keep from the casts (ADR-045): a hidden window's cast
//! streams black without ending, and a monitor's frames are drawn without the window.

use koke_pipewire::CursorMeta;

use super::unnegotiated::wakes_within;
use super::*;
use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::capture::Audience;
use crate::config::ModContext;

/// The session hides the windows called "*Bank*" from the shares.
fn hiding_banks(fixture: &mut Fixture) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a directory");
    let rule = "[[capture.hide]]\ntitle = \"*Bank*\"\n";
    std::fs::write(dir.path().join("config.toml"), rule).expect("a file");
    let state = fixture.state_mut();
    state.start_config(Some(dir.path().to_owned()), ModContext::Tty);
    assert!(state.config_load().refused.is_none());
    dir
}

/// The window is called `title`, and draws something new if it `draws`.
fn says(
    fixture: &mut Fixture,
    (app, toplevel): (&mut TestClient, ClientToplevel),
    title: &str,
    draws: bool,
) {
    app.set_title(toplevel, title).expect("a title");
    if draws {
        app.rewrite(toplevel, [0, 0, 8, 8]).expect("a commit");
    }
    fixture.settle(&mut [app]).expect("settled");
}

/// A window's cast goes black as its title comes to match, tells no cursor over it, and goes
/// on with the window once it is drawn anew under another title. Its stream stays as it is.
#[test]
fn a_hidden_windows_cast_streams_black() {
    let mut fixture = Fixture::new().expect("a fixture");
    let _dir = hiding_banks(&mut fixture);
    let mut drawer = FakeCaptureDrawer::new();
    fake_cursor(&mut fixture, 24);
    let (mut app, toplevel) = mapped(&mut fixture);
    let window = (fixture.state().windows().iter())
        .map(|(id, _)| id)
        .next()
        .expect("a window");
    let at = fixture.state().windows().shown_at(window).expect("shown");
    fixture.pointer_at(at.x() + 10.0, at.y() + 10.0);
    let source = CastSource::Window {
        id: published_window(&fixture),
    };
    let (_streams, stream, reply) = start_of(&mut fixture, source, CursorMode::Metadata);
    placed(&mut fixture, &stream, reply, WINDOW_FORMAT, 4);
    let mut next = |fixture: &mut Fixture| {
        let (contents, queued) = iteration(fixture, &stream, &mut drawer);
        assert_eq!(queued.len(), 1);
        let windows = (contents.into_iter())
            .filter(|content| [WINDOW, WITHHELD].contains(content))
            .collect::<Vec<_>>();
        (windows, queued[0].meta.cursor != Some(CursorMeta::Off))
    };
    assert_eq!(next(&mut fixture), (vec![WINDOW], true));

    says(&mut fixture, (&mut app, toplevel), "My Bank", false);
    assert_eq!(next(&mut fixture), (vec![WITHHELD], false), "at once");
    says(&mut fixture, (&mut app, toplevel), "My Bank", true);
    assert_eq!(next(&mut fixture), (vec![WITHHELD], false));
    says(&mut fixture, (&mut app, toplevel), "News", false);
    assert_eq!(next(&mut fixture), (vec![WITHHELD], false), "as drawn");
    says(&mut fixture, (&mut app, toplevel), "News", true);
    assert_eq!(next(&mut fixture), (vec![WINDOW], true));
    assert_eq!(stream.offers().len(), 1, "nothing is negotiated again");
}

/// The cursor a client captures over the window alone comes back as the cast queues the window's
/// frame, not as the frame is drawn.
#[test]
fn the_cursor_over_a_hidden_windows_cast_comes_back_with_a_frame_queued() {
    let mut fixture = Fixture::new().expect("a fixture");
    let _dir = hiding_banks(&mut fixture);
    let mut drawer = FakeCaptureDrawer::new();
    fake_cursor(&mut fixture, 24);
    let (mut app, toplevel) = mapped(&mut fixture);
    says(&mut fixture, (&mut app, toplevel), "My Bank", true);
    let window = fixture.state().windows().iter().next().expect("one").0;
    let at = fixture.state().windows().shown_at(window).expect("shown");
    fixture.pointer_at(at.x() + 10.0, at.y() + 10.0);
    let id = published_window(&fixture);
    let (_streams, stream) = window_cast(&mut fixture, id);
    let mut lister = fixture.connect().expect("a client");
    lister.bind_toplevel_list().expect("the list");
    fixture.settle(&mut [&mut lister]).expect("settled");
    let cursor = lister
        .capture_foreign_toplevel_cursor(0)
        .expect("a session");
    let mut told = |fixture: &mut Fixture| {
        fixture.settle(&mut [&mut lister]).expect("settled");
        lister.cursor_capture_told(cursor).expect("told").on
    };
    assert_eq!(iteration(&mut fixture, &stream, &mut drawer).0, [WITHHELD]);
    assert!(!told(&mut fixture));

    says(&mut fixture, (&mut app, toplevel), "News", true);
    next_deadline();
    assert_eq!(offscreen_contents(&mut fixture, &mut drawer), [WINDOW]);
    assert!(!told(&mut fixture), "it is on its way");
    drawer.complete();
    fixture.state_mut().refresh_published();
    assert_eq!(stream.take_queued().len(), 1);
    assert!(told(&mut fixture));
}

/// A cast that is black keeps the window's cursor from its other shares while the consumer has
/// every buffer, until it is given the window in one that was made anew, or ends for that.
#[test]
fn a_black_cast_without_a_free_buffer_keeps_the_cursor_until_it_goes_on_or_ends() {
    for goes_on in [true, false] {
        let clock = Pin::at(MonotonicClock.now());
        let mut fixture = Fixture::new().expect("a fixture");
        let _dir = hiding_banks(&mut fixture);
        let mut drawer = FakeCaptureDrawer::new();
        fake_cursor(&mut fixture, 24);
        let (mut app, toplevel) = mapped(&mut fixture);
        says(&mut fixture, (&mut app, toplevel), "My Bank", true);
        let window = fixture.state().windows().iter().next().expect("one").0;
        let at = fixture.state().windows().shown_at(window).expect("shown");
        fixture.pointer_at(at.x() + 10.0, at.y() + 10.0);
        let id = published_window(&fixture);
        let (_streams, stream) = window_cast(&mut fixture, id);
        let mut lister = fixture.connect().expect("a client");
        lister.bind_toplevel_list().expect("the list");
        fixture.settle(&mut [&mut lister]).expect("settled");
        let cursor = lister
            .capture_foreign_toplevel_cursor(0)
            .expect("a session");
        let mut told = |fixture: &mut Fixture| {
            fixture.settle(&mut [&mut lister]).expect("settled");
            lister.cursor_capture_told(cursor).expect("told").on
        };
        let pass = |fixture: &mut Fixture, time| {
            wakes_within(fixture, &clock, MonotonicClock.now(), time);
        };
        let mut fill = |fixture: &mut Fixture| {
            let mut drawn = Vec::new();
            loop {
                pass(fixture, Duration::from_millis(20));
                let new = offscreen_contents(fixture, &mut drawer);
                if new.is_empty() {
                    return drawn;
                }
                drawn.extend(new);
                drawer.complete();
                fixture.state_mut().refresh_published();
            }
        };
        let mut black = Vec::new();
        loop {
            says(&mut fixture, (&mut app, toplevel), "My Bank", true);
            let new = fill(&mut fixture);
            if new.is_empty() {
                break;
            }
            black.extend(new);
        }
        assert_eq!(black, [WITHHELD; 4]);
        assert!(!told(&mut fixture));

        says(&mut fixture, (&mut app, toplevel), "News", true);
        assert_eq!(fill(&mut fixture), [""; 0], "no buffer is free");
        assert!(!told(&mut fixture));
        pass(&mut fixture, Duration::from_secs(3));
        assert_eq!(stream.remakes(), 1);
        assert!(!told(&mut fixture), "none showed the window yet");
        if goes_on {
            stream.remove_buffers();
            stream.negotiate(WINDOW_FORMAT, 4);
            assert!(fixture.state_mut().dispatch_casts());
            assert_eq!(fill(&mut fixture)[0], WINDOW);
        } else {
            pass(&mut fixture, Duration::from_secs(30));
            assert!(stream.dropped());
        }
        assert!(told(&mut fixture), "goes on: {goes_on}");
    }
}

/// The contents of the next iteration's offscreens, drawn anew by `drawer` and not completed.
fn offscreen_contents(fixture: &mut Fixture, drawer: &mut FakeCaptureDrawer) -> Vec<&'static str> {
    let drawn = draw_offscreens(fixture, drawer, true).into_iter();
    drawn.map(|(_, _, content)| content).collect()
}

/// A monitor's cast does not ride the output's own frame while a window in it is hidden: its
/// frame comes from the draw without the window, and is queued as any other.
#[test]
fn a_monitors_cast_is_drawn_without_a_hidden_window() {
    let mut fixture = Fixture::new().expect("a fixture");
    let _dir = hiding_banks(&mut fixture);
    let mut drawer = FakeCaptureDrawer::new();
    let (mut app, toplevel) = mapped(&mut fixture);
    says(&mut fixture, (&mut app, toplevel), "My Bank", true);
    let (_streams, stream) = streaming(&mut fixture, 4);
    let id = fixture.output_id();
    let mut scene = fixture.state_mut().scene_for(id);
    assert!(scene.captures.is_empty());
    let redacted = scene.redacted.pop().expect("captures drawn apart");
    assert_eq!(redacted.audience, Audience::Share);
    assert_eq!(drawer.draw(redacted.captures), 1);
    drawer.complete();
    fixture.state_mut().refresh_published();
    assert_eq!(stream.take_queued().len(), 1);
}

/// While the frames of a monitor's cast cannot be drawn without a hidden window, the cast's own
/// deadline wakes nothing: the outputs draw once as the wait ends, and the cast goes on.
#[test]
fn a_cast_that_cannot_be_drawn_wakes_the_outputs_once_a_wait() {
    let start = MonotonicClock.now();
    let clock = Pin::at(start);
    let mut fixture = Fixture::new().expect("a fixture");
    let _dir = hiding_banks(&mut fixture);
    let (mut app, toplevel) = mapped(&mut fixture);
    says(&mut fixture, (&mut app, toplevel), "My Bank", true);
    let (_streams, _stream) = streaming(&mut fixture, 4);
    let id = fixture.output_id();
    let redacted = |fixture: &mut Fixture| fixture.state_mut().scene_for(id).redacted.len();
    assert_eq!(redacted(&mut fixture), 1, "the first frame is due");
    (fixture.state_mut()).redacted_captures_failed(id, Audience::Share);
    fixture.state_mut().take_redraw();

    let mut wakes = Vec::new();
    let end = start.checked_add(Duration::from_secs(1)).expect("a time");
    loop {
        // The iteration's end: the frame that was not drawn is answered.
        fixture.state_mut().refresh_published();
        let due = fixture.state().capture_deadline().expect("a deadline");
        assert!(wakes.len() < 100, "{wakes:?}");
        let now = due.max(MonotonicClock.now());
        clock.set(now);
        fixture.state_mut().capture_deadline_passed();
        if fixture
            .state_mut()
            .take_redraw()
            .iteration_damage()
            .is_some()
        {
            wakes.push(now.saturating_duration_since(start));
        }
        if now >= end {
            break;
        }
        assert_eq!(redacted(&mut fixture), 0, "they wait");
    }
    assert_eq!(wakes, [Duration::from_secs(1)]);
    assert_eq!(redacted(&mut fixture), 1, "drawn again");
}
