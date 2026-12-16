// SPDX-License-Identifier: GPL-3.0-or-later
//! kokectl's `toplevel` and `workspace` commands on a nested kokewm with the C# default
//! policy (m6-plan I4), the kokectl of `KOKEWM_E2E_KOKECTL` (which check-gpu.sh builds):
//! `toplevel list` names the windows by identifier and app_id (never a title), `toplevel
//! activate` and `toplevel close` go the way a taskbar's requests go (the policy decides);
//! `workspace list` shows the policy's twelve workspaces of the output, and `workspace
//! activate` switches the output as a taskbar's commit does, held while the session is
//! locked until the unlock. A `toplevel activate` the host never answers (stopped) is
//! FloatingPolicy's at its deadline, which allows it (m6-stage3-freeze.md 3 章の行 3).

use std::process::Output;
use std::time::Duration;

use kokewm_core::testkit::client::{ClientToplevel, TestClient};

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::host_process::Stopped;
use crate::input_client::InputClient;
use crate::nested_policy::{CsPolicy, WINDOW, shown};
use crate::nested_session::NestedSession;

/// A title kokectl and kokewm's log must not name (m3-plan 3.51).
const MARKER: &str = "kokewm-e2e-title-marker-41c9";
/// The app_ids of the two windows: `toplevel list` names them, kokewm's log never does
/// (m6-s11 2.1 の 14; J-5088 (5)).
const FIRST: &str = "kokewm-e2e-app-id-marker-first-7d3a";
const SECOND: &str = "kokewm-e2e-app-id-marker-second-7d3a";

/// Asserts that kokewm's log of `s` names neither the title nor an app_id.
fn assert_log_names_no_window(s: &NestedSession) {
    let log = s.kokewm.log();
    assert!(!log.contains(MARKER), "a title in kokewm's log");
    for app_id in [FIRST, SECOND] {
        assert!(!log.contains(app_id), "an app_id in kokewm's log: {app_id}");
    }
}
/// The variable that names the kokectl under test.
const KOKECTL_VAR: &str = "KOKEWM_E2E_KOKECTL";
/// How long kokewm and its host may take to do what kokectl asked.
const TIMEOUT: Duration = Duration::from_secs(30);
/// How long a test makes sure that nothing switched.
const QUIET: Duration = Duration::from_millis(700);
const POLL: Duration = Duration::from_millis(50);
/// How many workspaces the default policy declares for each monitor.
const WORKSPACES: usize = 12;

/// Runs kokectl with `args` against `s`'s kokewm, in its sandbox.
pub(crate) fn kokectl(s: &NestedSession, args: &[&str]) -> Output {
    let Some(bin) = std::env::var_os(KOKECTL_VAR) else {
        panic!("{KOKECTL_VAR} is not set: run e2e through scripts/check-gpu.sh");
    };
    let path = koke_ipc::address::socket_path(
        Some(s.sway.runtime_dir().as_os_str()),
        s.kokewm.socket().as_ref(),
    )
    .expect("the IPC socket's path");
    let mut command = s.sway.command(&bin);
    command.args(args).env("KOKEWM_SOCKET", &path);
    s.sway.assert_in_sandbox(&command);
    command.output().expect("kokectl runs")
}

/// kokectl's output of `args`, which must exit 0.
pub(crate) fn done(s: &NestedSession, args: &[&str]) -> String {
    let output = kokectl(s, args);
    assert_eq!(
        output.status.code(),
        Some(0),
        "kokectl {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("UTF-8")
}

/// One line of `toplevel list`: identifier, app_id, output and states.
#[derive(Debug)]
struct Listed {
    id: String,
    app_id: String,
    states: String,
}

fn toplevels(s: &NestedSession) -> Vec<Listed> {
    done(s, &["toplevel", "list"])
        .lines()
        .filter(|line| *line != "no mapped windows")
        .map(|line| {
            let mut words = line.splitn(3, ' ');
            let id = words.next().expect("an identifier").to_owned();
            let app_id = words.next().expect("an app_id").to_owned();
            Listed {
                id,
                app_id,
                states: words.next().unwrap_or_default().to_owned(),
            }
        })
        .collect()
}

/// Maps a window of `app_id`, titled with the marker.
fn map(c: &mut InputClient, app_id: &str) -> ClientToplevel {
    let toplevel = c.map_with(WINDOW, |client, toplevel| {
        client.set_app_id(toplevel, app_id).expect("an app_id");
        client.set_title(toplevel, MARKER).expect("a title");
    });
    c.until("the window is shown", |client| shown(client, toplevel));
    toplevel
}

/// Polls `listed` until `done` holds of it.
fn until<T: std::fmt::Debug>(
    what: &str,
    mut listed: impl FnMut() -> T,
    done: impl Fn(&T) -> bool,
) -> T {
    let mut last = None;
    let reached = poll(TIMEOUT, POLL, || {
        let now = listed();
        let hit = done(&now);
        last = Some(now);
        hit.then_some(())
    });
    assert!(reached.is_some(), "{what}: {last:?}");
    last.expect("listed")
}

#[test]
fn nested_kokectl_toplevel_list_activate_close() {
    let mut p = CsPolicy::start(Artifacts::new(
        "nested_kokectl_toplevel_list_activate_close",
    ));
    let first = map(&mut p.c, FIRST);
    let _second = map(&mut p.c, SECOND);
    // The policy activates the window that mapped last: activating the first is a change.
    let listed = until(
        "both windows listed, the second activated",
        || toplevels(&p.s),
        |t| t.len() == 2 && t[1].states.contains("activated"),
    );
    assert!(!listed[0].states.contains("activated"), "{listed:?}");
    let names: Vec<&str> = listed.iter().map(|t| t.app_id.as_str()).collect();
    assert_eq!(names, [FIRST, SECOND], "in the order they mapped");
    assert!(
        listed.iter().all(|t| t.states.starts_with("on nested-1")),
        "{listed:?}"
    );
    let id = listed[0].id.clone();

    done(&p.s, &["toplevel", "activate", &id]);
    until(
        "the first window activated",
        || toplevels(&p.s),
        |t| {
            t.iter()
                .any(|t| t.id == id && t.states.contains("activated"))
        },
    );

    done(&p.s, &["toplevel", "close", &id]);
    p.c.until(
        "the first window is asked to close",
        |client: &TestClient| client.close_requested(first),
    );

    let missing = kokectl(&p.s, &["toplevel", "activate", "nobody.0"]);
    assert_eq!(missing.status.code(), Some(1), "{missing:?}");
    let all =
        String::from_utf8_lossy(&missing.stderr).into_owned() + &done(&p.s, &["toplevel", "list"]);
    assert!(!all.contains(MARKER), "a title reached kokectl");
    assert_log_names_no_window(&p.s);
}

/// m6-plan C-32 (m6-stage3-freeze.md 3 章の行 3): a `toplevel activate` of a host that never
/// answers it (stopped with SIGSTOP, by the pid kokewm logged) times out, and FloatingPolicy
/// answers in its stead and allows it: the first window is activated, and kokewm logs the
/// missed answer.
#[test]
fn nested_toplevel_request_policy_timeout() {
    let mut p = CsPolicy::start(Artifacts::new("nested_toplevel_request_policy_timeout"));
    let _first = map(&mut p.c, FIRST);
    let _second = map(&mut p.c, SECOND);
    let listed = until(
        "both windows listed, the second activated",
        || toplevels(&p.s),
        |t| t.len() == 2 && t[1].states.contains("activated"),
    );
    let id = listed[0].id.clone();
    assert!(!listed[0].states.contains("activated"), "{listed:?}");
    let missed = p.missed();

    let stopped = Stopped::new(p.live_host(0));
    done(&p.s, &["toplevel", "activate", &id]);
    until(
        "the first window activated by FloatingPolicy",
        || toplevels(&p.s),
        |t| {
            t.iter()
                .any(|t| t.id == id && t.states.contains("activated"))
        },
    );
    assert!(
        p.missed() > missed,
        "kokewm logged the request the host did not answer"
    );
    drop(stopped);
    assert_log_names_no_window(&p.s);
    p.s.close_from_host();
}

/// One line of `workspace list`: identifier, name, output and whether it is active.
#[derive(Debug)]
struct Workspace {
    id: String,
    name: String,
    output: String,
    active: bool,
}

fn workspaces(s: &NestedSession) -> Vec<Workspace> {
    done(s, &["workspace", "list"])
        .lines()
        .map(|line| {
            let words: Vec<&str> = line.split(' ').collect();
            Workspace {
                id: words[0].to_owned(),
                name: words[1].to_owned(),
                output: words[3].to_owned(),
                active: line.ends_with(" (active)"),
            }
        })
        .collect()
}

/// The identifier of the workspace of `output` named `name`, and whether it is active.
fn named(listed: &[Workspace], output: &str, name: &str) -> (String, bool) {
    let w = listed
        .iter()
        .find(|w| w.output == output && w.name == name)
        .unwrap_or_else(|| panic!("no workspace {name} on {output}: {listed:?}"));
    (w.id.clone(), w.active)
}

#[test]
fn nested_kokectl_workspace_list_activate() {
    let mut p = CsPolicy::start(Artifacts::new("nested_kokectl_workspace_list_activate"));
    let window = map(&mut p.c, "e2e-window");
    let listed = until(
        "the output's twelve workspaces",
        || workspaces(&p.s),
        |w| w.iter().filter(|w| w.output == "nested-1").count() == WORKSPACES,
    );
    assert_eq!(listed.iter().filter(|w| w.active).count(), 1, "{listed:?}");
    let (first, first_active) = named(&listed, "nested-1", "1");
    let (second, _) = named(&listed, "nested-1", "2");
    assert!(first_active, "{listed:?}");

    done(&p.s, &["workspace", "activate", &second]);
    until(
        "the second workspace is active",
        || workspaces(&p.s),
        |w| named(w, "nested-1", "2").1 && !named(w, "nested-1", "1").1,
    );
    p.c.until("the first workspace's window is hidden", |c| {
        !shown(c, window)
    });

    // Locked: the activate is held, nothing switches until the unlock.
    let mut locker = InputClient::connect(&p.s.kokewm);
    locker.client().lock_session().expect("a lock");
    locker.until("the session is locked", TestClient::is_locked);
    done(&p.s, &["workspace", "activate", &first]);
    let _ = poll(QUIET, POLL, || None::<()>);
    assert!(
        named(&workspaces(&p.s), "nested-1", "2").1,
        "nothing switches while locked"
    );
    locker.client().unlock_session().expect("an unlock");
    locker.client().roundtrip_blocking().expect("a round trip");
    until(
        "the first workspace is active after the unlock",
        || workspaces(&p.s),
        |w| named(w, "nested-1", "1").1,
    );
    p.c.until("the window shows again", |c| shown(c, window));

    let missing = kokectl(&p.s, &["workspace", "activate", "999999"]);
    assert_eq!(missing.status.code(), Some(1), "{missing:?}");
}
