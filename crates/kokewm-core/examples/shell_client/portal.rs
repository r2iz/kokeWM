// SPDX-License-Identifier: GPL-3.0-or-later
//! `portal screenshot|pick-color` (m6-plan 7.2 s11-screenshot; m6-s11 2, 3): the client asks
//! xdg-desktop-portal's `Screenshot` (interactive) or `PickColor` on the session bus and stays
//! on the bus until the request's `Response`. The portal closes the requests of a caller that
//! left the bus, so a caller that leaves once it has the request's handle (`gdbus call`) would
//! withdraw every interactive pick at once. It records the call, then the answer's code,
//! whether it named a picture and the picked color, and each answer that comes in the second
//! after it (a request is answered once: a second fails the call); a caller stopped by Ctrl+C
//! (the plan's cancel) records the call alone. It lives in the example, not in testkit: kokewm-core
//! itself never uses zbus (ADR-007), and the bus is the one `DBUS_SESSION_BUS_ADDRESS` names
//! (never zbus's fallback to the user's bus).

use std::collections::HashMap;
use std::io::Write;
use std::sync::mpsc;
use std::time::Duration;

use koke_ipc::Value;
use kokewm_core::testkit::shell_client::{Ended, ShellClientError, record};
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const SCREENSHOT: &str = "org.freedesktop.portal.Screenshot";
const REQUEST: &str = "org.freedesktop.portal.Request";
/// The request's token, which names its path before the call (no answer can come unseen).
const TOKEN: &str = "kokewm_s11";
/// How long the client waits for the answer, unless told otherwise.
const DEFAULT_WAIT: Duration = Duration::from_secs(120);
/// How long the client stays on the bus after the first answer, to see a second one (CP-M6-R
/// R1-1: each request is answered once; m6-s11 2's s11-screenshot).
const AFTER_ANSWER: Duration = Duration::from_secs(1);

/// What the client asks the portal.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PortalCall {
    /// `Screenshot` with `interactive`: the user picks an area, a window or a screen.
    Screenshot,
    /// `PickColor`.
    PickColor,
}

impl PortalCall {
    fn method(self) -> &'static str {
        match self {
            Self::Screenshot => "Screenshot",
            Self::PickColor => "PickColor",
        }
    }
}

/// The arguments of `portal`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortalArgs {
    pub call: PortalCall,
    /// How long it waits for the answer (`--for`).
    pub wait: Option<Duration>,
}

/// The usage of `portal`.
pub const USAGE: &str = "portal screenshot|pick-color [--for SECONDS]";

/// Parses the arguments after `portal`: `screenshot|pick-color [--for SECONDS]`.
pub fn parse_portal_args(args: &[String]) -> Result<PortalArgs, ShellClientError> {
    let usage = || ShellClientError::Usage(USAGE.into());
    let (call, rest) = match args {
        [call, rest @ ..] if call == "screenshot" => (PortalCall::Screenshot, rest),
        [call, rest @ ..] if call == "pick-color" => (PortalCall::PickColor, rest),
        _ => return Err(usage()),
    };
    let wait = match rest {
        [] => None,
        [flag, value] if flag == "--for" => {
            let seconds: f64 = value
                .parse()
                .map_err(|_| ShellClientError::Usage(format!("--for {value}: not seconds")))?;
            Some(
                Duration::try_from_secs_f64(seconds)
                    .map_err(|e| ShellClientError::Usage(format!("--for {value}: {e}")))?,
            )
        }
        _ => return Err(usage()),
    };
    Ok(PortalArgs { call, wait })
}

/// The session bus `DBUS_SESSION_BUS_ADDRESS` names; none without it (the client never falls
/// back to a bus the environment does not name).
pub fn session_bus() -> Result<zbus::blocking::Connection, ShellClientError> {
    let address = std::env::var("DBUS_SESSION_BUS_ADDRESS")
        .map_err(|_| ShellClientError::Bus("no DBUS_SESSION_BUS_ADDRESS".into()))?;
    zbus::blocking::connection::Builder::address(address.as_str())
        .and_then(|b| b.build())
        .map_err(|e| ShellClientError::Bus(format!("the session bus {address}: {e}")))
}

/// Asks the portal on `conn` (the session bus) as `args` say and records to `out` (`now_ms`
/// the time of each record): the call, then each `Response` of its request, also those that
/// come within [`AFTER_ANSWER`] of the first. `Done` when the one answer is a success, `Failed`
/// when it is not (cancelled or refused) or when a second came, `TimedOut` without an answer
/// in time.
pub fn run_portal(
    conn: &zbus::blocking::Connection,
    args: &PortalArgs,
    mut now_ms: impl FnMut() -> u64,
    out: &mut impl Write,
) -> Result<Ended, ShellClientError> {
    let bus = |e: zbus::Error| ShellClientError::Bus(format!("the portal: {e}"));
    let sender = conn
        .unique_name()
        .ok_or_else(|| ShellClientError::Bus("no name on the session bus".into()))?
        .trim_start_matches(':')
        .replace('.', "_");
    let request = format!("{PORTAL_PATH}/request/{sender}/{TOKEN}");
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface(REQUEST)
        .and_then(|b| b.member("Response"))
        .and_then(|b| b.path(request.as_str()))
        .map_err(bus)?
        .build();
    let mut responses =
        zbus::blocking::MessageIterator::for_match_rule(rule, conn, None).map_err(bus)?;
    let mut options: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
    options.insert("handle_token", TOKEN.into());
    if args.call == PortalCall::Screenshot {
        options.insert("interactive", true.into());
    }
    let handle: OwnedObjectPath = conn
        .call_method(
            Some(PORTAL),
            PORTAL_PATH,
            Some(SCREENSHOT),
            args.call.method(),
            &("", options),
        )
        .map_err(bus)?
        .body()
        .deserialize()
        .map_err(bus)?;
    writeln!(
        out,
        "{}",
        record(
            now_ms(),
            &[
                ("event", Value::from("called")),
                ("method", Value::from(args.call.method())),
                ("handle_as_asked", Value::from(handle.as_str() == request)),
            ],
        )
    )?;
    out.flush()?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for message in &mut responses {
            let answer =
                message.and_then(|m| m.body().deserialize::<(u32, HashMap<String, OwnedValue>)>());
            if tx.send(answer).is_err() {
                return;
            }
        }
    });
    let answer = match rx.recv_timeout(args.wait.unwrap_or(DEFAULT_WAIT)) {
        Ok(answer) => answer,
        Err(mpsc::RecvTimeoutError::Timeout) => return Ok(Ended::TimedOut),
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            return Err(ShellClientError::Bus("the session bus ended".into()));
        }
    };
    let (code, results) = answer.map_err(bus)?;
    writeln!(out, "{}", response_record(now_ms(), code, &results))?;
    out.flush()?;
    let until = monotonic() + AFTER_ANSWER;
    let mut again = 0;
    while let Some(left) = until.checked_sub(monotonic()) {
        let Ok(answer) = rx.recv_timeout(left) else {
            break;
        };
        let (again_code, again_results) = answer.map_err(bus)?;
        writeln!(
            out,
            "{}",
            response_record(now_ms(), again_code, &again_results)
        )?;
        out.flush()?;
        again += 1;
    }
    Ok(if code == 0 && again == 0 {
        Ended::Done
    } else {
        Ended::Failed
    })
}

/// CLOCK_MONOTONIC now, for the wait after the first answer.
fn monotonic() -> Duration {
    let now = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    Duration::new(
        u64::try_from(now.tv_sec).unwrap_or(0),
        u32::try_from(now.tv_nsec).unwrap_or(0),
    )
}

/// The record of the request's `Response`: its code, whether it named a picture (never the
/// picture's path), and the picked color's three channels.
pub(crate) fn response_record(t: u64, code: u32, results: &HashMap<String, OwnedValue>) -> String {
    let mut fields = vec![
        ("event", Value::from("response")),
        ("response", Value::from(code)),
        ("uri", Value::from(results.contains_key("uri"))),
    ];
    let color = results
        .get("color")
        .and_then(|v| <(f64, f64, f64)>::try_from(v.clone()).ok());
    if let Some((r, g, b)) = color {
        fields.push(("color", Value::from(vec![r, g, b])));
    }
    record(t, &fields)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use zbus::zvariant::Value as DbusValue;

    use kokewm_core::testkit::daemons::{BusKind, PrivateBus};
    use kokewm_core::testkit::sandbox::Sandbox;

    use super::*;

    /// What the stand-in portal answers each request.
    #[derive(Copy, Clone)]
    enum Answer {
        Picture,
        Color(f64, f64, f64),
        Cancelled,
        Never,
        /// A picture, and the request's `Response` again a moment later.
        Twice,
    }

    /// xdg-desktop-portal's Screenshot as far as the client uses it: the request's path from
    /// the caller and its token, the answer a moment after the handle; the calls it was asked.
    struct FakePortal {
        answer: Answer,
        asked: Arc<Mutex<Vec<String>>>,
    }

    impl FakePortal {
        fn request(
            &self,
            method: &str,
            header: &zbus::message::Header<'_>,
            conn: &zbus::Connection,
            options: &HashMap<String, OwnedValue>,
        ) -> zbus::fdo::Result<OwnedObjectPath> {
            let failed = |what: &str| zbus::fdo::Error::Failed(what.into());
            let sender = header
                .sender()
                .ok_or_else(|| failed("no sender"))?
                .to_string();
            let token = options
                .get("handle_token")
                .and_then(|t| String::try_from(t.clone()).ok())
                .ok_or_else(|| failed("no handle_token"))?;
            let interactive = options
                .get("interactive")
                .and_then(|i| bool::try_from(i.clone()).ok());
            self.asked
                .lock()
                .unwrap()
                .push(format!("{method} interactive={interactive:?}"));
            let path = format!(
                "{PORTAL_PATH}/request/{}/{token}",
                sender.trim_start_matches(':').replace('.', "_")
            );
            let answer = self.answer;
            let conn = zbus::blocking::Connection::from(conn.clone());
            let signal_path = path.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                let mut results: HashMap<&str, DbusValue<'_>> = HashMap::new();
                let code = match answer {
                    Answer::Picture | Answer::Twice => {
                        results.insert("uri", "file:///nowhere/Screenshot.png".into());
                        0u32
                    }
                    Answer::Color(r, g, b) => {
                        results.insert("color", (r, g, b).into());
                        0
                    }
                    Answer::Cancelled => 1,
                    Answer::Never => return,
                };
                let times = if matches!(answer, Answer::Twice) {
                    2
                } else {
                    1
                };
                for n in 0..times {
                    if n > 0 {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    let _ = conn.emit_signal(
                        Some(sender.as_str()),
                        signal_path.as_str(),
                        REQUEST,
                        "Response",
                        &(code, &results),
                    );
                }
            });
            OwnedObjectPath::try_from(path).map_err(|e| failed(&e.to_string()))
        }
    }

    #[zbus::interface(name = "org.freedesktop.portal.Screenshot")]
    impl FakePortal {
        fn screenshot(
            &self,
            #[zbus(header)] header: zbus::message::Header<'_>,
            #[zbus(connection)] conn: &zbus::Connection,
            _parent: String,
            options: HashMap<String, OwnedValue>,
        ) -> zbus::fdo::Result<OwnedObjectPath> {
            self.request("Screenshot", &header, conn, &options)
        }

        fn pick_color(
            &self,
            #[zbus(header)] header: zbus::message::Header<'_>,
            #[zbus(connection)] conn: &zbus::Connection,
            _parent: String,
            options: HashMap<String, OwnedValue>,
        ) -> zbus::fdo::Result<OwnedObjectPath> {
            self.request("PickColor", &header, conn, &options)
        }
    }

    /// Runs `call` against a stand-in portal that answers `answer`: what the client ended
    /// with, its records, and the calls the portal was asked.
    fn ask(name: &str, call: PortalCall, answer: Answer) -> (Ended, Vec<Value>, Vec<String>) {
        let sandbox = Sandbox::for_test(name).expect("a sandbox");
        let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
        let address = bus.address().to_str().expect("UTF-8").to_owned();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let _portal = zbus::blocking::connection::Builder::address(address.as_str())
            .and_then(|b| b.name(PORTAL))
            .and_then(|b| {
                b.serve_at(
                    PORTAL_PATH,
                    FakePortal {
                        answer,
                        asked: Arc::clone(&asked),
                    },
                )
            })
            .and_then(|b| b.build())
            .expect("the portal's stand-in");
        let conn = zbus::blocking::connection::Builder::address(address.as_str())
            .and_then(|b| b.build())
            .expect("the caller's connection");
        let mut out = Vec::new();
        let args = PortalArgs {
            call,
            wait: Some(Duration::from_secs(2)),
        };
        let mut t = 0;
        let ended = run_portal(
            &conn,
            &args,
            || {
                t += 1;
                t
            },
            &mut out,
        )
        .expect("the call");
        let mut codec = koke_ipc::LineCodec::default();
        codec.push(&out);
        let mut records = Vec::new();
        while let Some(line) = codec.next_value::<Value>().expect("JSON lines") {
            records.push(line);
        }
        let asked = asked.lock().unwrap().clone();
        (ended, records, asked)
    }

    fn event(record: &Value) -> &str {
        record["event"].as_str().unwrap_or("")
    }

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|&a| a.to_owned()).collect()
    }

    /// `portal`'s arguments parse; what it does not take is a usage error.
    #[test]
    fn the_portal_arguments_parse() {
        assert_eq!(
            parse_portal_args(&strings(&["screenshot"])).expect("parsed"),
            PortalArgs {
                call: PortalCall::Screenshot,
                wait: None,
            }
        );
        assert_eq!(
            parse_portal_args(&strings(&["pick-color", "--for", "30"])).expect("parsed"),
            PortalArgs {
                call: PortalCall::PickColor,
                wait: Some(Duration::from_secs(30)),
            }
        );
        for bad in [
            &[][..],
            &["shot"],
            &["screenshot", "--for"],
            &["screenshot", "--after", "1"],
        ] {
            assert!(parse_portal_args(&strings(bad)).is_err(), "{bad:?}");
        }
    }

    /// The client stays on the bus until the answer of its interactive screenshot, and
    /// records the call and the answer without the picture's path.
    #[test]
    fn an_interactive_screenshot_waits_on_the_bus_for_its_answer() {
        let (ended, records, asked) = ask("portal-shot", PortalCall::Screenshot, Answer::Picture);
        assert_eq!(asked, ["Screenshot interactive=Some(true)"]);
        assert_eq!(ended, Ended::Done, "{records:?}");
        assert_eq!(
            records.iter().map(event).collect::<Vec<_>>(),
            ["called", "response"]
        );
        assert_eq!(records[0]["handle_as_asked"], Value::from(true));
        assert_eq!(records[1]["response"], Value::from(0));
        assert_eq!(records[1]["uri"], Value::from(true));
        assert!(!records[1].to_string().contains("nowhere"), "{records:?}");
    }

    /// PickColor's answer is recorded with its color; a cancelled answer is `Failed`; no
    /// answer in time is `TimedOut` with the call alone recorded.
    #[test]
    fn pick_color_and_the_unanswered_calls_are_recorded() {
        let (ended, records, asked) = ask(
            "portal-pick",
            PortalCall::PickColor,
            Answer::Color(1.0, 0.5, 0.0),
        );
        assert_eq!(asked, ["PickColor interactive=None"]);
        assert_eq!(ended, Ended::Done);
        assert_eq!(records[1]["color"], Value::from(vec![1.0, 0.5, 0.0]));
        let (ended, records, _) = ask("portal-cancel", PortalCall::Screenshot, Answer::Cancelled);
        assert_eq!(ended, Ended::Failed);
        assert_eq!(records[1]["response"], Value::from(1));
        let (ended, records, _) = ask("portal-never", PortalCall::Screenshot, Answer::Never);
        assert_eq!(ended, Ended::TimedOut);
        assert_eq!(records.iter().map(event).collect::<Vec<_>>(), ["called"]);
    }

    /// CP-M6-R R1-1: the client keeps every `Response` of its request, also a short while after
    /// the first, so that a second one is seen: both are recorded, and it fails.
    #[test]
    fn a_second_response_is_recorded_and_fails_the_call() {
        let (ended, records, _) = ask("portal-twice", PortalCall::Screenshot, Answer::Twice);
        assert_eq!(
            records.iter().map(event).collect::<Vec<_>>(),
            ["called", "response", "response"],
            "{records:?}"
        );
        assert_eq!(ended, Ended::Failed, "{records:?}");
        let (ended, records, _) = ask("portal-once", PortalCall::Screenshot, Answer::Picture);
        assert_eq!(ended, Ended::Done);
        assert_eq!(records.len(), 2, "{records:?}");
    }
}
