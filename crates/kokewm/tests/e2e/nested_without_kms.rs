// SPDX-License-Identifier: GPL-3.0-or-later
//! A nested kokewm's faces of what only a TTY drives (m5a-plan 6.1's nested e2e): a nested
//! kokewm has no KMS, so no planes, scanout or VRR. It serves the content-type global all the
//! same, and a client's content type reaches its window, while `kokectl output status` says
//! that only a TTY drives VRR (`nested_content_type`; the headless backend's twin is
//! `headless_vrr`); its dmabuf feedback is the render tranche alone, for the default and for a
//! fullscreen window, which a TTY offers its primary plane's scanout tranche
//! (`nested_dmabuf_feedback_render_only`); and the presentation feedback follows its frames
//! by their IDs (m5a-plan 4.10): each commit a frame callback paced is presented by the frame
//! that took it, later frames later (`nested_presentation_follows_frame_ids`).

use std::time::Duration;

use koke_ipc::{ErrorCode, Request, Response, VrrMode, reply};
use kokewm_core::testkit::client::{
    ClientToplevel, ContentKind, FeedbackEvent, ShmContents, TestClient,
};

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::headless::ask;
use crate::nested_session::{Host, NestedSession};
use crate::stats_log::Outcome;
use crate::sway::HostRenderer;

const TIMEOUT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(20);
/// The commits the presentation test makes, one a frame callback.
const COMMITS: usize = 120;
/// CLOCK_MONOTONIC's id: the presentation clock.
const CLOCK_MONOTONIC: u32 = 1;

/// A nested kokewm in sway's 1920x1080 output (the Vulkan host renderer).
fn session(test: &str) -> NestedSession {
    NestedSession::start(
        Artifacts::new(test),
        Host::full_hd(HostRenderer::Vulkan, 1.0),
        &[],
    )
}

/// Round trips with `client` until `done` holds.
fn until(client: &mut TestClient, what: &str, done: impl Fn(&TestClient) -> bool) {
    let reached = poll(TIMEOUT, POLL, || {
        client
            .roundtrip_blocking()
            .unwrap_or_else(|e| panic!("{what}: the connection to kokewm failed: {e:?}"));
        done(client).then_some(())
    });
    assert!(reached.is_some(), "{what}: not within {TIMEOUT:?}");
}

/// A fullscreen window of `client`, drawn white at the size its configure asked for.
fn fullscreen_window(client: &mut TestClient, app_id: &str) -> ClientToplevel {
    let window = client.create_toplevel_without_commit().expect("a toplevel");
    client.set_app_id(window, app_id).expect("an app_id");
    client.set_fullscreen(window).expect("fullscreen");
    client.commit(window).expect("the initial commit");
    until(client, "the window is configured", |c| {
        c.is_configured(window)
    });
    let configure = client.last_configure(window).expect("the configure");
    let (width, height) = configure.size;
    assert!(
        configure.fullscreen && width > 0 && height > 0,
        "{configure:?}"
    );
    client
        .ack_configure_and_attach_shm(window, ShmContents::White { width, height })
        .expect("the first frame");
    window
}

/// The content type `kokectl debug toplevels` tells of the toplevel of `app_id`, if it lists
/// one.
fn listed_content_type(s: &NestedSession, app_id: &str) -> Option<String> {
    let response = ask(
        &s.sway,
        &s.kokewm,
        &Request::DebugToplevels { focused: false },
    );
    let Response::Ok(payload) = response else {
        panic!("the toplevels were refused: {response:?}");
    };
    reply::decode::<reply::Toplevels>(payload)
        .expect("the toplevels")
        .toplevels
        .into_iter()
        .find(|t| t.app_id == app_id)
        .map(|t| t.content_type)
}

/// The content-type global is served nested too, and a client's value reaches its window;
/// VRR is a TTY's: `kokectl output status` says so of the nested output, and `output NAME vrr`
/// is refused as unsupported.
#[test]
fn nested_content_type() {
    let mut s = session("nested_content_type");
    let mut client = s.kokewm.connect();
    assert_eq!(
        client.announced_globals("wp_content_type_manager_v1"),
        1,
        "the content-type global"
    );
    let window = fullscreen_window(&mut client, "content-type-nested");
    client.roundtrip_blocking().expect("a round trip");
    let listed = poll(TIMEOUT, POLL, || {
        listed_content_type(&s, "content-type-nested")
    });
    assert_eq!(listed.as_deref(), Some("none"), "mapped, without a type");

    client
        .set_content_type(window, ContentKind::Video)
        .expect("a content type");
    client.commit(window).expect("a commit");
    client.roundtrip_blocking().expect("a round trip");
    let video = poll(TIMEOUT, POLL, || {
        listed_content_type(&s, "content-type-nested").filter(|t| t == "video")
    });
    assert_eq!(video.as_deref(), Some("video"), "the client's value");

    let response = ask(&s.sway, &s.kokewm, &Request::OutputStatus);
    let Response::Ok(payload) = response else {
        panic!("the status was refused: {response:?}");
    };
    let status = reply::decode::<reply::OutputStatuses>(payload).expect("the status");
    assert_eq!(status.outputs.len(), 1, "{status:?}");
    let output = &status.outputs[0];
    assert!(output.vrr.unsupported.is_some(), "{status:?}");
    let refused = ask(
        &s.sway,
        &s.kokewm,
        &Request::OutputVrr {
            output: output.name.clone(),
            mode: VrrMode::Always,
            save: false,
        },
    );
    assert!(
        matches!(
            &refused,
            Response::Error {
                code: ErrorCode::Unsupported,
                ..
            }
        ),
        "{refused:?}"
    );

    drop(client);
    s.close_from_host();
}

/// The default feedback has the renderer's formats in render tranches alone (no scanout
/// flag), and so does a fullscreen window's surface feedback (a TTY's primary plane would
/// offer such a window its scanout tranche first): the same tranches as the default's.
#[test]
fn nested_dmabuf_feedback_render_only() {
    let mut s = session("nested_dmabuf_feedback_render_only");
    let mut client = s.kokewm.connect();
    client
        .request_dmabuf_feedback()
        .expect("the default feedback");
    until(&mut client, "the default feedback", |c| {
        c.dmabuf_feedback().is_some()
    });
    let default = client.dmabuf_feedback().expect("the default").clone();
    assert!(!default.tranches.is_empty(), "{default:?}");
    assert!(
        default
            .tranches
            .iter()
            .all(|t| !t.scanout && !t.formats.is_empty() && t.target_device == default.main_device),
        "render tranches on the main device alone: {default:?}"
    );

    let window = fullscreen_window(&mut client, "feedback-nested");
    client
        .request_surface_dmabuf_feedback(window)
        .expect("the surface feedback");
    until(&mut client, "the surface feedback", |c| {
        c.surface_dmabuf_feedback(window).is_some()
    });
    // A few frames: a feedback a frame's judgement sent would come by then.
    for _ in 0..10 {
        let done = client.frames_done(window);
        client
            .redraw(window, [0, 0, 64, 64])
            .expect("a frame of the window");
        until(&mut client, "the frame callback", |c| {
            c.frames_done(window) > done
        });
    }
    let surface = client
        .surface_dmabuf_feedback(window)
        .expect("the surface feedback");
    assert_eq!(surface.main_device, default.main_device);
    assert_eq!(
        surface.tranches, default.tranches,
        "the fullscreen window's feedback is the default's render tranches"
    );

    drop(client);
    s.close_from_host();
}

/// A window commits after each frame callback, asking each commit's presentation feedback:
/// each is told, presented (one commit a frame: none is superseded), in the order of the
/// commits, each shown later than the one before (the frame that took it came later: frames
/// are told by their IDs); and kokewm submitted at least a frame for each.
#[test]
fn nested_presentation_follows_frame_ids() {
    let mut s = session("nested_presentation_follows_frame_ids");
    let mut client = s.kokewm.connect();
    assert_eq!(client.presentation_clock(), Some(CLOCK_MONOTONIC));
    let window = fullscreen_window(&mut client, "presentation-nested");
    let mut sent = Vec::new();
    for n in 0..COMMITS {
        let done = client.frames_done(window);
        let feedback = client
            .request_presentation_feedback(window)
            .expect("a presentation feedback");
        let x = i32::try_from(n % 16).expect("a small number") * 32;
        client
            .redraw(window, [x, 0, 32, 32])
            .expect("a frame of the window");
        sent.push(feedback);
        until(&mut client, "the frame callback", |c| {
            c.frames_done(window) > done
        });
    }
    until(&mut client, "every feedback told", |c| {
        sent.iter().all(|f| c.feedback_event(*f).is_some())
    });

    let order = client.feedback_order();
    let told: Vec<usize> = sent
        .iter()
        .map(|f| order.iter().position(|o| o == f).expect("told"))
        .collect();
    assert!(
        told.windows(2).all(|w| w[0] < w[1]),
        "told in the order of the commits: {told:?}"
    );
    let mut last = None;
    for (n, feedback) in sent.iter().enumerate() {
        let Some(FeedbackEvent::Presented(p)) = client.feedback_event(*feedback) else {
            panic!(
                "commit {n} was not presented: {:?}",
                client.feedback_event(*feedback)
            );
        };
        if let Some(before) = last {
            assert!(
                p.time > before,
                "commit {n} shown no later than the one before"
            );
        }
        last = Some(p.time);
    }

    drop(client);
    s.close_from_host();
    let submitted = s
        .stats()
        .iter()
        .filter(|l| l.outcome == Outcome::Submitted)
        .count();
    assert!(
        submitted >= COMMITS,
        "{submitted} frames submitted for {COMMITS} commits"
    );
}
