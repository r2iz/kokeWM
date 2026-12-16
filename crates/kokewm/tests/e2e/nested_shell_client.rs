// SPDX-License-Identifier: GPL-3.0-or-later
//! S11's test client (`testkit::shell_client`, which `examples/shell_client` runs on the TTY;
//! m6-plan 7.0, m6-s11 3) against a nested kokewm with the C# default policy, as on the TTY
//! (its workspaces; its placing each window before the first configure), through the client's
//! check that the socket's server is kokewm: the three watches record a test window's map and
//! close, the workspaces and the heads, by ids, names and states and never its title;
//! `workspace activate` activates the output's second workspace with a `done`; and the churn
//! of tty-run.sh's count of windows (S11_CHURN_COUNT) makes the subscriber that does not read
//! lag, then read a snapshot, every line JSON with its seq in order (s11-events' numbers).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use koke_ipc::{LineCodec, Value};
use kokewm_core::testkit::client::ShmContents;
use kokewm_core::testkit::shell_client::{
    ActivateArgs, ActivateTarget, CHURN_TITLE, Ended, Stop, SubscriberArgs, Watched,
    connect_ipc_to_kokewm, connect_to_kokewm, run_ipc_subscriber, run_toplevel_churn, run_watch,
    run_workspace_activate,
};

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::nested_policy::CsPolicy;
use crate::tty_run_script::script_value;

/// The milliseconds of CLOCK_MONOTONIC now, as the example's.
fn now_ms() -> u64 {
    let now = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    u64::try_from(now.tv_sec).unwrap_or(0) * 1000
        + u64::try_from(now.tv_nsec).unwrap_or(0) / 1_000_000
}

/// The JSON records of `out`.
fn records(out: &[u8]) -> Vec<Value> {
    let mut codec = LineCodec::default();
    codec.push(out);
    let mut lines = Vec::new();
    while let Some(line) = codec.next_value::<Value>().expect("JSON records") {
        lines.push(line);
    }
    lines
}

fn event(record: &Value) -> Option<&str> {
    record.get("event").and_then(Value::as_str)
}

#[test]
fn nested_shell_client_watches_and_activates() {
    let mut p = CsPolicy::start(Artifacts::new("nested_shell_client"));
    let socket = p.s.kokewm.socket_path().to_owned();
    let (tx, rx) = mpsc::channel();
    // The watches record until the activation is told (not for a fixed time, which a slow
    // host's first placement or declaration could outlast): their last round trip then holds
    // every event kokeWM sent before it. The toplevels' is then told to end as kokeWM's exit
    // tells it (SIGTERM), the others as their input's end does (CP-M6-R R4-1).
    let watched_enough = Arc::new(AtomicBool::new(false));
    let watches: Vec<_> = [Watched::Toplevels, Watched::Workspaces, Watched::Outputs]
        .into_iter()
        .map(|watched| {
            let socket = socket.clone();
            let tx = tx.clone();
            let enough = Arc::clone(&watched_enough);
            thread::spawn(move || {
                let mut client = connect_to_kokewm(&socket).expect("kokewm's socket");
                let mut out = Vec::new();
                tx.send(()).expect("ready");
                let told = if watched == Watched::Toplevels {
                    Stop::Terminated
                } else {
                    Stop::InputEnded
                };
                let ended = run_watch(
                    &mut client,
                    watched,
                    None,
                    now_ms,
                    || {
                        if enough.load(Ordering::Relaxed) {
                            told
                        } else {
                            Stop::No
                        }
                    },
                    &mut out,
                )
                .expect("the watch runs");
                (watched, ended, out)
            })
        })
        .collect();
    for _ in 0..3 {
        rx.recv().expect("each watch connected");
    }

    let mut window = connect_to_kokewm(&socket).expect("kokewm's socket");
    let toplevel = window.create_toplevel_without_commit().expect("a window");
    window
        .set_title(toplevel, &format!("{CHURN_TITLE}-1"))
        .expect("its title");
    window.commit(toplevel).expect("its first commit");
    let configured = poll(Duration::from_secs(30), Duration::from_millis(20), || {
        window.roundtrip_blocking().expect("a round trip");
        window.is_configured(toplevel).then_some(())
    });
    assert!(configured.is_some(), "the policy placed the window");
    window
        .ack_configure_and_attach_shm(toplevel, ShmContents::Zero)
        .expect("mapped");
    window.roundtrip_blocking().expect("a round trip");
    thread::sleep(Duration::from_millis(500));
    window.destroy_toplevel(toplevel).expect("closed");
    window.roundtrip_blocking().expect("a round trip");

    let mut activate = connect_to_kokewm(&socket).expect("kokewm's socket");
    let output = activate
        .output_names()
        .into_iter()
        .next()
        .expect("the nested output's name");
    // The policy declares its workspaces after its hello: the procedure runs once they are.
    let mut bar = connect_to_kokewm(&socket).expect("kokewm's socket");
    let m = bar.bind_workspaces().expect("the workspace global");
    let declared = poll(Duration::from_secs(30), Duration::from_millis(20), || {
        bar.roundtrip_blocking().expect("a round trip");
        let group = bar.workspace_group_of(m, &output)?;
        (bar.workspace_groups(m)[group].workspaces.len() >= 2).then_some(())
    });
    assert!(declared.is_some(), "the policy's workspaces on {output}");
    drop(bar);
    let mut out = Vec::new();
    let ended = run_workspace_activate(
        &mut activate,
        &ActivateArgs {
            targets: vec![ActivateTarget {
                output: output.clone(),
                number: 2,
            }],
            after: Duration::from_millis(200),
            wait: Some(Duration::from_secs(10)),
        },
        now_ms,
        &mut out,
    )
    .expect("the activation runs");
    let activated = records(&out);
    assert_eq!(ended, Ended::Done, "{activated:#?}");
    let target = activated
        .iter()
        .find(|r| event(r) == Some("bound"))
        .and_then(|r| r.get("workspace").and_then(Value::as_u64))
        .expect("it bound its target");
    assert!(
        activated.iter().any(|r| event(r) == Some("state")
            && r.get("workspace").and_then(Value::as_u64) == Some(target)
            && r.get("state")
                .and_then(Value::as_u64)
                .is_some_and(|s| s & 1 != 0)),
        "{activated:#?}"
    );

    watched_enough.store(true, Ordering::Relaxed);
    for watch in watches {
        let (watched, ended, out) = watch.join().expect("the watch ended");
        assert_eq!(ended, Ended::Done);
        let text = String::from_utf8(out.clone()).expect("UTF-8 records");
        assert!(!text.contains(CHURN_TITLE), "{watched:?}: {text}");
        let lines = records(&out);
        let events: Vec<&str> = lines.iter().filter_map(event).collect();
        let how = if watched == Watched::Toplevels {
            "term"
        } else {
            "done"
        };
        assert_eq!(events.last(), Some(&"ended"), "{watched:?}: {text}");
        assert_eq!(
            lines
                .last()
                .and_then(|r| r.get("how"))
                .and_then(Value::as_str),
            Some(how),
            "{watched:?}: {text}"
        );
        match watched {
            Watched::Toplevels => {
                for wanted in ["toplevel", "output_enter", "done", "closed"] {
                    assert!(events.contains(&wanted), "{wanted}: {text}");
                }
            }
            Watched::Workspaces => {
                for wanted in ["group", "output_enter", "workspace", "state", "done"] {
                    assert!(events.contains(&wanted), "{wanted}: {text}");
                }
            }
            Watched::Outputs => {
                assert!(
                    lines.iter().any(|r| event(r) == Some("name")
                        && r.get("name").and_then(Value::as_str) == Some(output.as_str())),
                    "{text}"
                );
                assert!(events.contains(&"done"), "{text}");
            }
        }
    }
    drop((window, activate));
    p.s.close_from_host();
}

#[test]
fn nested_shell_client_churn_lags_a_subscriber() {
    let artifacts = Artifacts::new("nested_shell_client_churn");
    let count: usize = script_value("S11_CHURN_COUNT")
        .parse()
        .expect("tty-run.sh's churn count");
    let read_now = artifacts.path("read-now");
    let mut p = CsPolicy::start(artifacts);
    let s = &mut p.s;
    let ipc = koke_ipc::address::socket_path(
        Some(s.sway.runtime_dir().as_os_str()),
        s.kokewm.socket().as_ref(),
    )
    .expect("the IPC socket's path");
    let stream = connect_ipc_to_kokewm(&ipc).expect("kokewm's IPC socket");
    let args = SubscriberArgs {
        read_when: Some(read_now.clone()),
        wait: Some(Duration::from_secs(600)),
    };
    let subscriber = thread::spawn(move || {
        let mut out = Vec::new();
        let ended = run_ipc_subscriber(stream, &args, now_ms, &mut out).expect("it subscribes");
        (ended, out)
    });

    let mut client = connect_to_kokewm(s.kokewm.socket_path()).expect("kokewm's socket");
    let mut out = Vec::new();
    let ended = run_toplevel_churn(&mut client, count, now_ms, &mut out).expect("the churn");
    assert_eq!(ended, Ended::Done);
    let churned = records(&out);
    assert_eq!(
        churned
            .last()
            .and_then(|r| r.get("unmapped"))
            .and_then(Value::as_u64),
        u64::try_from(count).ok()
    );
    std::fs::write(&read_now, "").expect("the subscriber may read");
    let (ended, out) = subscriber.join().expect("the subscriber ended");
    assert_eq!(ended, Ended::Done);
    let text = String::from_utf8(out.clone()).expect("UTF-8 records");
    assert!(!text.contains(CHURN_TITLE), "no title in what it read");
    let lines = records(&out);
    // It read to its quiet end: kokeWM did not close the stream, nor cut a line (R4-7).
    let last = lines.last().expect("its records");
    assert_eq!(event(last), Some("ended"), "{text}");
    assert_eq!(
        last.get("how").and_then(Value::as_str),
        Some("quiet"),
        "{text}"
    );
    assert_eq!(
        last.get("partial_bytes").and_then(Value::as_u64),
        Some(0),
        "{text}"
    );
    assert!(
        lines.iter().all(|r| r.get("invalid").is_none()),
        "every line JSON"
    );
    // Each line's seq is the one before's plus one, and at the lag plus the events it lost.
    let seqs: Vec<(u64, u64)> = lines
        .iter()
        .filter_map(|r| {
            let lost = r.get("lagged").and_then(Value::as_u64).unwrap_or(0);
            Some((r.get("seq")?.as_u64()?, lost))
        })
        .collect();
    assert!(
        seqs.windows(2)
            .all(|w| w[0].0.checked_add(1 + w[1].1) == Some(w[1].0)),
        "seq in order: {seqs:?}"
    );
    let lagged = lines
        .iter()
        .position(|r| r.get("lagged").is_some())
        .expect("the unread subscriber lagged: S11_CHURN_COUNT is too small");
    assert!(
        lines[lagged + 1..]
            .iter()
            .find_map(event)
            .is_some_and(|e| e == "sync" || e == "sync_chunk"),
        "a snapshot after the lag: {:#?}",
        &lines[lagged..]
    );
    let bytes: u64 = lines
        .iter()
        .filter_map(|r| r.get("bytes").and_then(Value::as_u64))
        .sum();
    eprintln!(
        "s11-events on a nested kokewm: {count} windows, {} lines read ({bytes} bytes), lagged at line {lagged}",
        seqs.len()
    );
    drop(client);
    s.close_from_host();
}
