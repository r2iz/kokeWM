// SPDX-License-Identifier: GPL-3.0-or-later
//! VRR's faces in a real kokewm without a host (m5a-plan V3's e2e, on the headless backend:
//! the same state and globals as nested, without sway): the content-type global is served,
//! a test client's content type reaches its window (`kokectl debug toplevels`), and
//! `kokectl output status` says that only a TTY drives VRR (and `output NAME vrr` is refused).

use std::time::Duration;

use koke_ipc::{ErrorCode, Request, Response, VrrMode, reply};
use kokewm_core::testkit::client::{ClientToplevel, ContentKind, ShmContents, TestClient};
use nix::sys::signal::Signal;

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::headless::{HeadlessSession, ask};
use crate::kokewm::{Kokewm, Launch};

const EXIT_TIMEOUT: Duration = Duration::from_secs(20);
const TIMEOUT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(20);

/// Round trips with `client` until `done` holds of `toplevel`.
fn until(
    client: &mut TestClient,
    toplevel: ClientToplevel,
    what: &str,
    done: impl Fn(&TestClient, ClientToplevel) -> bool,
) {
    let reached = poll(TIMEOUT, POLL, || {
        client
            .roundtrip_blocking()
            .unwrap_or_else(|e| panic!("{what}: the connection to kokewm failed: {e:?}"));
        done(client, toplevel).then_some(())
    });
    assert!(reached.is_some(), "{what}: not within {TIMEOUT:?}");
}

/// The content type `kokectl debug toplevels` tells of the toplevel of `app_id`, if it lists
/// one.
fn listed_content_type(session: &HeadlessSession, kokewm: &Kokewm, app_id: &str) -> Option<String> {
    let response = ask(session, kokewm, &Request::DebugToplevels { focused: false });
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

#[test]
fn headless_content_type_reaches_the_window_and_vrr_is_a_ttys() {
    let artifacts = Artifacts::new("headless_content_type_reaches_the_window_and_vrr_is_a_ttys");
    let session = HeadlessSession::start();
    let args = [
        "--backend",
        "headless",
        "--outputs",
        "1920x1080@60",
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

    let mut client = kokewm.connect();
    assert_eq!(
        client.announced_globals("wp_content_type_manager_v1"),
        1,
        "the content-type global"
    );
    let toplevel = client.create_toplevel().expect("a toplevel");
    client
        .set_app_id(toplevel, "content-type-e2e")
        .expect("an app_id");
    until(&mut client, toplevel, "the window is configured", |c, t| {
        c.is_configured(t)
    });
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::Pattern)
        .expect("the first commit");
    client.roundtrip_blocking().expect("a round trip");
    let listed = poll(TIMEOUT, POLL, || {
        listed_content_type(&session, &kokewm, "content-type-e2e")
    });
    assert_eq!(
        listed.as_deref(),
        Some("none"),
        "mapped, without a content type"
    );

    client
        .set_content_type(toplevel, ContentKind::Game)
        .expect("a content type");
    client.commit(toplevel).expect("a commit");
    client.roundtrip_blocking().expect("a round trip");
    let game = poll(TIMEOUT, POLL, || {
        listed_content_type(&session, &kokewm, "content-type-e2e").filter(|t| t == "game")
    });
    assert_eq!(
        game.as_deref(),
        Some("game"),
        "the client's value reached the window"
    );

    let response = ask(&session, &kokewm, &Request::OutputStatus);
    let Response::Ok(payload) = response else {
        panic!("the status was refused: {response:?}");
    };
    let status = reply::decode::<reply::OutputStatuses>(payload).expect("the status");
    assert_eq!(status.outputs.len(), 1);
    assert_eq!(status.outputs[0].name, "HEADLESS-1");
    assert!(status.outputs[0].vrr.unsupported.is_some(), "{status:?}");
    let refused = ask(
        &session,
        &kokewm,
        &Request::OutputVrr {
            output: "HEADLESS-1".into(),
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
    kokewm.signal(Signal::SIGTERM);
    kokewm.expect_exit(0, EXIT_TIMEOUT);
    let failures = kokewm.exit_check_failures();
    assert!(failures.is_empty(), "failed exit checks: {failures:#?}");
}
