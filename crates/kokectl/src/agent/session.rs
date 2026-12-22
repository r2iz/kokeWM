// SPDX-License-Identifier: GPL-3.0-or-later
//! `kokectl agent session`: kokeWMs of an agent's own, apart from the user's desktop.
//!
//! | Module | One sentence |
//! |---|---|
//! | `registry` | the sessions' directories under the runtime directory, each held by a lock |
//! | `supervisor` | one session's process: starts its kokeWM and applications and ends them |
//! | `app_sandbox` | the bubblewrap command an application runs in |
//! | `output_log` | the start of what a process writes, in a file of bounded size |
//!
//! Nothing here falls back to the user's kokeWM: a session is named, or the command fails.

mod app_sandbox;
mod output_log;
mod registry;
mod supervisor;
#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::fmt;
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use koke_ipc::{LineCodec, Value};

use registry::SessionId;

/// The hidden command a session's own process runs.
const SUPERVISE: &str = "__supervise";
const LINE: usize = 16 * 1024;
/// How long a supervisor may take to answer; its longest work is ending the session.
const ANSWER: Duration = Duration::from_secs(30);
/// The most pixels a side of a session's output.
const MAX_SIDE: u32 = 4096;

/// Why a session command failed: what programs tell apart, and what people read.
#[derive(Debug)]
pub(super) struct SessionError {
    code: &'static str,
    message: String,
}

impl SessionError {
    fn new(code: &'static str, message: impl fmt::Display) -> Self {
        Self {
            code,
            message: message.to_string(),
        }
    }

    fn start(e: impl fmt::Display) -> Self {
        Self::new("start_failed", e)
    }

    fn reply(&self) -> Value {
        object([
            ("ok", false.into()),
            ("code", self.code.into()),
            ("error", self.message.as_str().into()),
        ])
    }

    /// The failure a supervisor answered with. Its code is one of ours.
    fn from_reply(reply: &Value) -> Self {
        let code = ["invalid_request", "limit", "start_failed", "launch_failed"]
            .into_iter()
            .find(|code| reply["code"] == *code)
            .unwrap_or("start_failed");
        Self::new(code, reply["error"].as_str().unwrap_or("no answer"))
    }
}

type Result<T> = std::result::Result<T, SessionError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backend {
    Headless,
    Nested,
}

impl Backend {
    fn name(self) -> &'static str {
        match self {
            Self::Headless => "headless",
            Self::Nested => "nested",
        }
    }
}

/// What a session is made as.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Spec {
    backend: Backend,
    size: (u32, u32),
    /// As kokewm takes it, which checks its value.
    scale: String,
    /// Ends when its standard input closes, instead of after idling.
    owned: bool,
}

#[derive(Debug, PartialEq)]
enum Action {
    Create(Spec),
    Supervise(Spec),
    List,
    Attach(SessionId),
    Launch(SessionId, Vec<OsString>),
    Close(SessionId),
}

/// A command of `kokectl agent session`.
#[derive(Debug, PartialEq)]
pub(crate) struct SessionCommand {
    action: Action,
    json: bool,
}

/// The command of the arguments after `agent session`; the error is a usage error.
pub(crate) fn parse(args: &[OsString]) -> std::result::Result<SessionCommand, String> {
    let split = args.iter().position(|a| a == "--").unwrap_or(args.len());
    let (own, program) = args.split_at(split);
    let mut words = own
        .iter()
        .map(|a| a.to_str().ok_or_else(|| format!("{a:?} is not Unicode")))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let given = words.len();
    words.retain(|w| *w != "--json");
    let json = words.len() < given;
    if given - words.len() > 1 {
        return Err("--json is given twice".into());
    }
    let id = |id: &str| {
        SessionId::parse(id).ok_or_else(|| format!("{id:?} is not a session's identifier"))
    };
    let action = match (words.as_slice(), program) {
        (["create", flags @ ..], []) => Action::Create(spec(flags)?),
        ([SUPERVISE, flags @ ..], []) => Action::Supervise(spec(flags)?),
        (["list"], []) => Action::List,
        (["attach", session], []) => Action::Attach(id(session)?),
        (["close", session], []) => Action::Close(id(session)?),
        (["launch", session], [_, program, ..]) if !program.is_empty() => {
            Action::Launch(id(session)?, args[split + 1..].to_vec())
        }
        (["launch", ..], _) => return Err("agent session launch needs ID -- PROGRAM".into()),
        _ => return Err("agent session needs create, list, attach, launch or close".into()),
    };
    Ok(SessionCommand { action, json })
}

fn spec(flags: &[&str]) -> std::result::Result<Spec, String> {
    let (mut backend, mut size, mut scale, mut owned) = (None, None, None, false);
    let mut flags = flags.iter();
    while let Some(&flag) = flags.next() {
        let twice = match flag {
            "--headless" => backend.replace(Backend::Headless).is_some(),
            "--nested" => backend.replace(Backend::Nested).is_some(),
            "--owned" => std::mem::replace(&mut owned, true),
            "--size" => size.replace(parse_size(flags.next())?).is_some(),
            "--scale" => scale.replace(parse_scale(flags.next())?).is_some(),
            _ => return Err(format!("agent session create does not take {flag:?}")),
        };
        if twice {
            return Err("agent session create takes one backend, and each option once".into());
        }
    }
    Ok(Spec {
        backend: backend.ok_or("agent session create needs --headless or --nested")?,
        size: size.unwrap_or((1280, 800)),
        scale: scale.unwrap_or_else(|| "1".into()),
        owned,
    })
}

fn parse_size(value: Option<&&str>) -> std::result::Result<(u32, u32), String> {
    value
        .and_then(|v| v.split_once('x'))
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        .filter(|(w, h)| [w, h].iter().all(|side| (1..=MAX_SIDE).contains(*side)))
        .ok_or_else(|| format!("--size needs WIDTHxHEIGHT, at most {MAX_SIDE} a side"))
}

fn parse_scale(value: Option<&&str>) -> std::result::Result<String, String> {
    value
        .filter(|v| v.parse::<f64>().is_ok_and(|s| (0.5..=8.0).contains(&s)))
        .map(|v| (*v).to_owned())
        .ok_or_else(|| "--scale needs a number from 0.5 to 8".into())
}

impl SessionCommand {
    /// Carries out the command and prints its outcome; false when it failed.
    pub(crate) fn execute(self) -> bool {
        let (done, plain): (Result<Value>, fn(&Value) -> String) = match self.action {
            Action::Supervise(spec) => return supervisor::run(&spec),
            Action::Create(spec) => (create(&spec), |r| line(&r["session"])),
            Action::List => (list(), table),
            Action::Attach(id) => (ask(&id, &request("info")), |r| line(&r["agent_socket"])),
            Action::Close(id) => (ask(&id, &request("close")), |_| String::new()),
            Action::Launch(id, argv) => (launch(&id, &argv), |r| line(&r["pid"])),
        };
        if let Err(e) = &done {
            eprintln!("kokectl: {}", e.message);
        }
        match &done {
            Ok(reply) if self.json => println!("{reply}"),
            Ok(reply) => print!("{}", plain(reply)),
            Err(e) if self.json => println!("{}", e.reply()),
            Err(_) => {}
        }
        done.is_ok()
    }
}

/// A string without its quotes, or another value as it is, on a line.
fn line(value: &Value) -> String {
    match value.as_str() {
        Some(text) => format!("{text}\n"),
        None => format!("{value}\n"),
    }
}

fn table(reply: &Value) -> String {
    let mut lines = "SESSION\tBACKEND\tSTATE\tCONNECTIONS\n".to_owned();
    for s in reply["sessions"].as_array().into_iter().flatten() {
        let text = |key: &str| s[key].as_str().unwrap_or_default().to_owned();
        lines += &format!(
            "{}\t{}\t{}\t{}\n",
            text("session"),
            text("backend"),
            text("state"),
            s["connections"]
        );
    }
    lines
}

fn object<const N: usize>(fields: [(&str, Value); N]) -> Value {
    fields.into_iter().collect()
}

fn request(op: &str) -> Value {
    object([("op", op.into())])
}

/// Starts the session's own process, which outlives this one, and waits for its report. An
/// owned session's process keeps this one's standard input.
fn create(spec: &Spec) -> Result<Value> {
    let program = std::env::current_exe().map_err(SessionError::start)?;
    let mut command = Command::new(program);
    command
        .args(["agent", "session", SUPERVISE])
        .arg(format!("--{}", spec.backend.name()))
        .args(["--size", &format!("{}x{}", spec.size.0, spec.size.1)])
        .args(["--scale", &spec.scale])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if spec.owned {
        command.arg("--owned").stdin(Stdio::inherit());
    } else {
        command.stdin(Stdio::null());
    }
    let mut child = command.spawn().map_err(SessionError::start)?;
    let mut report = String::new();
    BufReader::new(child.stdout.take().expect("a piped output"))
        .read_line(&mut report)
        .map_err(SessionError::start)?;
    if report.is_empty() {
        let _ = child.wait();
        return Err(SessionError::start("the session ended as it started"));
    }
    decode(report.as_bytes())
}

fn list() -> Result<Value> {
    let sessions: Vec<Value> = registry::live()?
        .iter()
        // One that ends meanwhile is none.
        .filter_map(|id| ask(id, &request("info")).ok())
        .collect();
    Ok(object([("ok", true.into()), ("sessions", sessions.into())]))
}

fn launch(id: &SessionId, argv: &[OsString]) -> Result<Value> {
    let argv = argv
        .iter()
        .map(|a| a.to_str().map(Value::from))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| {
            SessionError::new("invalid_request", "the program's arguments are not Unicode")
        })?;
    ask(
        id,
        &object([("op", "launch".into()), ("argv", argv.into())]),
    )
}

/// One request to the supervisor of `id`.
fn ask(id: &SessionId, request: &Value) -> Result<Value> {
    let line = LineCodec::new(LINE - 1)
        .encode(request)
        .map_err(|e| SessionError::new("invalid_request", e))?;
    let mut stream = open(&registry::path(id)?.join(registry::CONTROL), id)?;
    let lost = |e| SessionError::new("start_failed", format!("the session gave no answer: {e}"));
    stream.set_read_timeout(Some(ANSWER)).map_err(lost)?;
    stream.set_write_timeout(Some(ANSWER)).map_err(lost)?;
    stream.write_all(&line).map_err(lost)?;
    let mut answer = Vec::new();
    BufReader::new(stream)
        .read_until(b'\n', &mut answer)
        .map_err(lost)?;
    decode(&answer)
}

fn decode(line: &[u8]) -> Result<Value> {
    let mut codec = LineCodec::new(LINE - 1);
    codec.push(line);
    match codec.next_value::<Value>() {
        Ok(Some(reply)) if reply["ok"] == true => Ok(reply),
        Ok(Some(reply)) => Err(SessionError::from_reply(&reply)),
        _ => Err(SessionError::start("the session gave no answer")),
    }
}

fn open(path: &Path, id: &SessionId) -> Result<UnixStream> {
    UnixStream::connect(path)
        .map_err(|e| SessionError::new("not_found", format!("no session {id} to connect to: {e}")))
}

/// A connection to the agent socket of the session `id`, on which its kokeWM serves the
/// agent protocol. The caller checks that `hello` answers `dedicated`.
pub(crate) fn connect(id: &str) -> anyhow::Result<UnixStream> {
    let id = SessionId::parse(id)
        .ok_or_else(|| anyhow::anyhow!("{id:?} is not a session's identifier"))?;
    registry::path(&id)
        .and_then(|dir| open(&dir.join(registry::AGENT), &id))
        .map_err(|e| anyhow::anyhow!(e.message))
}
