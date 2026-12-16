// SPDX-License-Identifier: GPL-3.0-or-later
//! M2 O3 in the nested loop: kokectl's `policy restart` ends the running policy host and
//! starts the next, through the IPC's answer; the requests the nested mode cannot do are
//! `unsupported` or `not_found`, with the reason.

use std::fs;
use std::path::Path;
use std::time::Duration;

use koke_gpu::testing::GpuSlot;
use koke_ipc::{ErrorCode, OutputSelector, Request, Response, Value};
use koke_policy::contract::{FromPolicy, Hello};
use koke_policy::session::PROTOCOL_VERSION;
use koke_policy::wire::Encoder;
use koke_time::Clock;

use super::Session;
use crate::app::clock::MonotonicClock;
use crate::app::env_import::SessionKind;
use crate::app::ipc::answer;

/// How long a policy host may take to start.
const PATIENCE: Duration = Duration::from_secs(10);
/// How long the next policy host may take to start once a restart was asked for: less than
/// the 3 s after which kokeWM cuts a host that answers no ping (as the test's does), and so
/// starts the next one itself.
const RESTART_PATIENCE: Duration = Duration::from_secs(2);

/// The shell's `printf` format that writes the frame of a policy host's `Hello`.
fn hello_printf() -> String {
    let hello = FromPolicy::Hello(Hello {
        protocol_version: PROTOCOL_VERSION,
        host_name: "script".into(),
        min_version: 0,
    });
    let frame = Encoder::default().encode(hello).expect("a frame");
    frame.iter().map(|byte| format!("\\{byte:03o}")).collect()
}

/// A `config.toml` whose policy host notes its pid in `starts`, says `Hello` and reads its
/// channel; without an input method.
fn config_toml(starts: &Path) -> String {
    let script = format!(
        r#"echo $$ >> "{}"; printf "{}" >&"$KOKE_POLICY_FD"; exec cat <&"$KOKE_POLICY_FD" > /dev/null"#,
        starts.display(),
        hello_printf()
    );
    format!("[ime]\nenabled = false\n\n[policy]\nhost = [\"/bin/sh\", \"-c\", '{script}']\n")
}

/// The pids the policy hosts noted, in order.
fn started(starts: &Path) -> Vec<String> {
    fs::read_to_string(starts)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

impl Session {
    /// Iterates until `done` holds, for at most `patience`.
    fn within(&mut self, patience: Duration, what: &str, mut done: impl FnMut(&Session) -> bool) {
        let start = MonotonicClock.now();
        while !done(self) {
            assert!(
                MonotonicClock.now().saturating_duration_since(start) < patience,
                "{what}"
            );
            self.iterate(None);
        }
    }
}

/// The code and the message of a failure.
fn refusal(response: Response) -> (ErrorCode, String) {
    match response {
        Response::Error { code, message } => (code, message),
        ok => panic!("{ok:?}"),
    }
}

/// m2-plan O3: `policy restart` ends the policy host, which the supervisor starts again at
/// once; `ime restart` without an input method is `not_found`, and the nested mode neither
/// changes nor powers its output (`unsupported`).
#[test]
fn kokectl_restarts_the_policy_host_and_says_what_the_nested_mode_cannot_do() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let starts = dir.path().join("starts");
    fs::write(dir.path().join("config.toml"), config_toml(&starts)).expect("written");
    let config_dir = dir.path().to_str().expect("a UTF-8 path");
    let mut s = Session::start(&["--config-dir", config_dir]);
    let handle = s.app.handle.clone();
    s.app.runtime.start_services(
        &handle,
        |app| &mut app.runtime,
        &[],
        "kokewm-test-none",
        SessionKind::Nested,
    );
    s.within(PATIENCE, "the policy host did not start", |_| {
        started(&starts).len() == 1
    });

    let restarted = answer(&mut s.app, Request::PolicyRestart);
    assert_eq!(restarted, Response::Ok(Value::Null));
    s.within(
        RESTART_PATIENCE,
        "the policy host did not start again",
        |_| started(&starts).len() == 2,
    );
    let (ime, ime_says) = refusal(answer(&mut s.app, Request::ImeRestart));
    let (scale, scale_says) = refusal(answer(
        &mut s.app,
        Request::OutputScale {
            output: "nested-1".into(),
            scale: 2.0,
            save: false,
        },
    ));
    let (power, power_says) = refusal(answer(
        &mut s.app,
        Request::OutputPower {
            output: OutputSelector::All,
            on: false,
        },
    ));

    let pids = started(&starts);
    assert_ne!(pids[0], pids[1], "a new instance");
    assert_eq!(ime, ErrorCode::NotFound, "{ime_says}");
    assert!(ime_says.contains("input method"), "{ime_says}");
    assert_eq!(scale, ErrorCode::Unsupported, "{scale_says}");
    assert_eq!(power, ErrorCode::Unsupported, "{power_says}");
    s.end();
}
