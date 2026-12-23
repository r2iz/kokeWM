// SPDX-License-Identifier: GPL-3.0-or-later
//! `kokectl agent`: what reaches kokeWM's agent socket.
//!
//! | Module | One sentence |
//! |---|---|
//! | `commands` | the arguments of the agent commands, and what each prints |
//! | `broker` | the process that keeps a handle's connection, and carries out commands on it |
//! | `connection` | one version 2 connection to an agent socket |
//! | `fd_stream` | a socket read together with the file descriptors its peer sends |
//! | `sealed` | reads a memory file another process handed over |
//! | `endpoint` | the kokeWM a command names: the user's, or a dedicated session's |
//! | `end_reason` | what kokeWM's word for why a grant ended means |
//! | `last_words` | why a handle ended, for the commands that come after |
//! | `private_dir` | a directory only the user can enter |
//! | `keys` | the names of keys |
//! | `session` | kokeWMs of an agent's own |
//!
//! `agent run` is here: the isolated agent gets two pipes, and only kokectl holds the
//! compositor connection.

mod broker;
mod commands;
mod connection;
mod end_reason;
mod endpoint;
mod fd_stream;
mod keys;
mod last_words;
mod private_dir;
mod sealed;
mod session;
#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::io::{BufReader, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;

use anyhow::{Context, bail};
use koke_ipc::{LineCodec, Value};

pub(crate) use commands::AgentCommand;
use connection::{IMAGE_FD, MAX_REPLY, MAX_REQUEST, read_message};

/// Runs `argv` isolated, with `stream` as its agent connection. If an `environment` is given,
/// the agent must start with `hello`, and gets no further unless that is where it leads.
fn run_isolated(
    argv: &[OsString],
    dotnet: bool,
    stream: UnixStream,
    environment: Option<&'static str>,
) -> anyhow::Result<()> {
    let child = sandbox(argv, dotnet)
        .spawn()
        .context("cannot start the isolated agent with /usr/bin/bwrap")?;
    mediate(child, stream, environment)
}

const DOTNET: [&str; 14] = [
    "--proc",
    "/proc",
    "--ro-bind",
    "/usr/share/dotnet",
    "/usr/share/dotnet",
    "--setenv",
    "HOME",
    "/tmp",
    "--setenv",
    "DOTNET_SYSTEM_GLOBALIZATION_INVARIANT",
    "1",
    "--setenv",
    "DOTNET_CLI_TELEMETRY_OPTOUT",
    "1",
];

/// The command that runs `argv` in its sandbox. `dotnet` adds the .NET runtime, and the /proc
/// of the sandbox's own processes, which it needs.
fn sandbox(argv: &[OsString], dotnet: bool) -> Command {
    let mut command = Command::new("/usr/bin/bwrap");
    command
        .env_clear()
        .current_dir("/")
        .args([
            "--unshare-user",
            "--disable-userns",
            "--unshare-pid",
            "--unshare-ipc",
            "--unshare-net",
            "--unshare-uts",
            "--new-session",
            "--die-with-parent",
            "--cap-drop",
            "ALL",
            "--clearenv",
            "--setenv",
            "PATH",
            "/usr/bin",
            "--ro-bind",
            "/usr/bin",
            "/usr/bin",
            "--ro-bind",
            "/usr/lib",
            "/usr/lib",
            "--ro-bind-try",
            "/usr/lib64",
            "/usr/lib64",
            "--symlink",
            "usr/bin",
            "/bin",
            "--symlink",
            "usr/lib",
            "/lib",
            "--symlink",
            "usr/lib64",
            "/lib64",
            "--dev-bind",
            "/dev/null",
            "/dev/null",
            "--tmpfs",
            "/tmp",
            "--chdir",
            "/tmp",
        ])
        .args(dotnet.then_some(DOTNET).into_iter().flatten())
        .arg("--")
        .args(argv)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    command
}

fn mediate(
    mut child: Child,
    stream: UnixStream,
    environment: Option<&'static str>,
) -> anyhow::Result<()> {
    let result = relay(&mut child, &stream, environment);
    let _ = stream.shutdown(Shutdown::Both);
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().context("cannot wait for the isolated agent")?;
    result?;
    if !status.success() {
        bail!("bubblewrap or the isolated agent failed ({status})");
    }
    Ok(())
}

/// End on the first EOF in either direction. Even if the other pipe is blocked, closing
/// the connection immediately revokes any outstanding request or grant.
fn relay(
    child: &mut Child,
    stream: &UnixStream,
    environment: Option<&'static str>,
) -> anyhow::Result<()> {
    let mut requests = BufReader::new(child.stdout.take().context("no agent stdout")?);
    let mut replies = child.stdin.take().context("no agent stdin")?;
    let mut writer = stream.try_clone()?;
    let mut reader = BufReader::new(stream.try_clone()?);
    writer.set_write_timeout(Some(crate::TIMEOUT))?;
    let (ended, first) = mpsc::channel();
    let agent = ended.clone();
    let (greeted, greeting) = mpsc::channel();
    thread::Builder::new().spawn(move || {
        let result = (|| {
            // Nothing but hello is sent before a reply told where the connection leads.
            while environment.is_some() {
                let hello = read_message(&mut requests, MAX_REQUEST)?.context("no hello")?;
                if hello["op"] != "hello" {
                    bail!("an agent of a dedicated session starts with hello");
                }
                forward(&hello, &mut writer)?;
                if greeting.recv()? {
                    break;
                }
            }
            forward_requests(requests, &mut writer)
        })();
        let _ = agent.send(result);
    })?;
    thread::Builder::new().spawn(move || {
        let result = (|| {
            while let Some(environment) = environment {
                let hello = read_message(&mut reader, MAX_REPLY)?.context("no reply to hello")?;
                let hello = without_image_fd(hello);
                // A refused hello led nowhere, and the agent may say it another way.
                let refused = hello["ok"] == false;
                if !refused && (hello["ok"] != true || hello["environment"] != environment) {
                    bail!("the connection does not lead to a {environment} kokeWM");
                }
                replies.write_all(&LineCodec::new(MAX_REPLY - 1).encode(&hello)?)?;
                greeted.send(!refused)?;
                if !refused {
                    break;
                }
            }
            while let Some(reply) = read_message(&mut reader, MAX_REPLY)? {
                let reply = without_image_fd(reply);
                replies.write_all(&LineCodec::new(MAX_REPLY - 1).encode(&reply)?)?;
            }
            bail!("agent connection closed")
        })();
        let _ = ended.send(result);
    })?;
    first.recv()?.context("agent relay failed")
}

/// `reply` as the isolated agent gets it: its pipes carry no file descriptors, and so
/// [`forward`] refuses the operation too.
fn without_image_fd(mut reply: Value) -> Value {
    if let Some(named) = reply.get_mut("capabilities").and_then(Value::as_array_mut) {
        named.retain(|name| name != IMAGE_FD);
    }
    reply
}

/// Sends on every request the agent may make, until the end of `input`.
fn forward_requests(input: impl Read, output: &mut impl Write) -> anyhow::Result<()> {
    let mut input = BufReader::new(input);
    while let Some(request) = read_message(&mut input, MAX_REQUEST)? {
        forward(&request, output)?;
    }
    Ok(())
}

/// Only re-encode the parsed value. Never pass the original, potentially ambiguous
/// spelling of an operation across the sandbox boundary.
fn forward(request: &Value, output: &mut impl Write) -> anyhow::Result<()> {
    match request["op"].as_str() {
        Some(
            "hello" | "request" | "status" | "release" | "observe" | "image_read" | "wait" | "move"
            | "button" | "scroll" | "key" | "text" | "click" | "scroll_at" | "chord",
        ) => {}
        _ => bail!("operation unavailable to isolated agents"),
    }
    output.write_all(&LineCodec::new(MAX_REQUEST - 1).encode(request)?)?;
    Ok(())
}
