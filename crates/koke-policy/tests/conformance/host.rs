// SPDX-License-Identifier: GPL-3.0-or-later
//! A policy host process (the C# default policy's executable) as a subject: started as kokeWM
//! starts it, with one end of a socketpair as its `KOKE_POLICY_FD` (here its standard input),
//! and spoken to over the wire as kokeWM speaks, in the vector's stage: each message in that
//! version's shape (`tier::outgoing`), the whole world after Welcome, then before a request or
//! an event whose world changed, the whole world again (stage 1) or what changed (stage 2's
//! `WorldDelta`; a host that asks for a `Resync` lost the world it follows, which a vector
//! never makes it). A stage-2 host opens each session with `ResetDeclarations` and every
//! declaration of its opening in one batch (ADR-022 decision 15). A host cannot reconnect, so
//! each session is a new process.

use std::ffi::OsString;
use std::io::{ErrorKind, Read, Write};
use std::net::Shutdown;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::{Child, Command as Process, Stdio};
use std::time::{Duration, Instant};

use koke_policy::contract::{Command, Event, FromPolicy, Request, RequestKind, ToPolicy, World};
use koke_policy::session::{PROTOCOL_VERSIONS, Versions};
use koke_policy::wire::{Decoder, Encoder};
use koke_policy::{delta, tier};

use crate::runner::{Answered, Subject};

/// How long the host may take to start and say hello, to send any message, and to exit.
const PATIENCE: Duration = Duration::from_secs(20);

/// Starts a session's host process with `argv`, and keeps how long its answers took.
pub(crate) struct Host {
    argv: Vec<OsString>,
    session: Option<Session>,
    /// Each answer's request kind, how long it took, and whether it was its session's first.
    answers: Vec<(&'static str, Duration, bool)>,
}

impl Host {
    pub(crate) fn new(argv: Vec<OsString>) -> Self {
        assert!(!argv.is_empty(), "a host has a program");
        Self {
            argv,
            session: None,
            answers: Vec::new(),
        }
    }

    /// How long the answers took: the slowest of each kind, and of each session's first.
    pub(crate) fn timings(&self) -> String {
        let slowest = |keep: &dyn Fn(&(&str, Duration, bool)) -> bool| {
            self.answers
                .iter()
                .filter(|a| keep(a))
                .map(|a| a.1)
                .max()
                .unwrap_or_default()
        };
        let mut all: Vec<Duration> = self.answers.iter().map(|a| a.1).collect();
        all.sort();
        format!(
            "{} answers, median {:?}; slowest manage {:?}, binding {:?}, activate {:?}, \
             first of a session {:?}",
            all.len(),
            all.get(all.len() / 2).copied().unwrap_or_default(),
            slowest(&|a| a.0 == "manage"),
            slowest(&|a| a.0 == "binding"),
            slowest(&|a| a.0 == "activate"),
            slowest(&|a| a.2),
        )
    }

    fn session(&mut self) -> &mut Session {
        self.session.as_mut().expect("a session is open")
    }
}

impl Subject for Host {
    fn connect(&mut self, world: &World, version: u32) -> Vec<Command> {
        assert!(self.session.is_none(), "one session at a time");
        let (session, opening) = Session::start(&self.argv, world, version);
        self.session = Some(session);
        opening
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "how long another process takes to answer is wall time; nothing is injected into it"
    )]
    fn request(&mut self, world: &World, request: &Request) -> Answered {
        let session = self.session();
        let started = Instant::now();
        session.sync_world(world);
        session.send(ToPolicy::Request(request.clone()));
        let mut commands = Vec::new();
        let answer = loop {
            match session.receive() {
                FromPolicy::Answer(answer) => break answer,
                FromPolicy::Commands(more) => commands.extend(more),
                other => panic!("the host sent {other:?} while a request awaited its answer"),
            }
        };
        let took = started.elapsed();
        let first = !std::mem::replace(&mut session.answered, true);
        let kind = match request.kind {
            RequestKind::Manage { .. } => "manage",
            RequestKind::Binding { .. } => "binding",
            RequestKind::Activate { .. } => "activate",
            RequestKind::ActivateGroup { .. } => "activate group",
            RequestKind::Toplevel(_) => "toplevel",
        };
        self.answers.push((kind, took, first));
        Answered {
            answer,
            took,
            commands,
        }
    }

    fn notify(&mut self, world: &World, event: &Event) -> Vec<Command> {
        let session = self.session();
        session.sync_world(world);
        session.send(ToPolicy::Event(event.clone()));
        session.sync().concat()
    }

    fn disconnect(&mut self) {
        self.session.take().expect("a session is open").end();
    }
}

/// One host process and kokeWM's end of its connection.
struct Session {
    child: Child,
    stream: UnixStream,
    decoder: Decoder,
    /// The contract's version kokeWM welcomed the host in.
    version: u32,
    /// The whole world the host has: the last one sent, or made by the changes sent.
    world: World,
    nonce: u64,
    /// Whether the host answered a request in this session.
    answered: bool,
}

impl Session {
    /// Starts the host; after its hello, welcomes it in `version`, sends the whole `world`,
    /// and returns the commands the host sends first.
    fn start(argv: &[OsString], world: &World, version: u32) -> (Self, Vec<Command>) {
        let (ours, theirs) = UnixStream::pair().expect("a socketpair");
        let child = Process::new(&argv[0])
            .args(&argv[1..])
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .env_remove("DISPLAY")
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .env("KOKE_POLICY_FD", "0")
            // .NET's diagnostics would make a socket in the temporary directory.
            .env("DOTNET_EnableDiagnostics", "0")
            .stdin(Stdio::from(OwnedFd::from(theirs)))
            .stdout(Stdio::null())
            .spawn()
            .unwrap_or_else(|e| panic!("{argv:?} does not start: {e}"));
        ours.set_read_timeout(Some(PATIENCE))
            .expect("a read timeout");
        let mut session = Self {
            child,
            stream: ours,
            decoder: Decoder::default(),
            version,
            world: world.clone(),
            nonce: 0,
            answered: false,
        };
        // The vector's stage: kokeWM speaks it, and so must the host (a vector of the first
        // stage welcomes a host of the second in the first, as M3's kokeWM does).
        let stage = Versions::new(version, version).expect("a version");
        let protocol_version = match session.receive() {
            FromPolicy::Hello(hello) => Versions::of_hello(&hello)
                .filter(|theirs| PROTOCOL_VERSIONS.highest_shared(*theirs).is_some())
                .and_then(|theirs| stage.highest_shared(theirs))
                .unwrap_or_else(|| {
                    panic!("the host speaks version {version} of this contract: {hello:?}")
                }),
            other => panic!("the host says hello first, not {other:?}"),
        };
        session.send(koke_policy::session::welcome(protocol_version));
        session.send(ToPolicy::FullState(world.clone()));
        let opening = session.sync();
        if version >= 2 {
            opens_with_one_reset(&opening);
        }
        (session, opening.concat())
    }

    /// Sends `message` in the shape of the session's version (as kokeWM does), unless that
    /// version has no such message.
    fn send(&mut self, message: ToPolicy) {
        let Some(message) = tier::outgoing(message, self.version) else {
            return;
        };
        let frame = Encoder::default()
            .encode(message)
            .expect("a message of the vectors fits a frame");
        self.stream
            .write_all(&frame)
            .unwrap_or_else(|e| panic!("the host does not read: {e}"));
    }

    fn receive(&mut self) -> FromPolicy {
        let mut buf = [0; 4096];
        loop {
            match self.decoder.next_message() {
                Ok(Some(message)) => return message,
                Ok(None) => {}
                Err(e) => panic!("the host sent something that is no message of the contract: {e}"),
            }
            match self.stream.read(&mut buf) {
                Ok(0) => panic!("the host closed the connection"),
                Ok(n) => self.decoder.push(&buf[..n]),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => panic!("the host sent nothing for {PATIENCE:?}: {e}"),
            }
        }
    }

    /// Sends what changed of `world` if the host has another: the whole world in the first
    /// stage, its changes from the second (nothing when only the serial changed: the host
    /// keeps the world it holds, whose serial the next change is from, as kokeWM's
    /// `app::policy::remote` keeps what it sent).
    fn sync_world(&mut self, world: &World) {
        if self.world == *world {
            return;
        }
        let change = if self.version >= 2 {
            let change = delta::diff(&self.world, world);
            if delta::is_empty(&change) {
                return;
            }
            ToPolicy::WorldDelta(change)
        } else {
            ToPolicy::FullState(world.clone())
        };
        self.world = world.clone();
        self.send(change);
    }

    /// The batches of commands (each `Commands` message) the host sends before it answers a
    /// ping, which it answers after everything sent before it.
    fn sync(&mut self) -> Vec<Vec<Command>> {
        self.nonce += 1;
        let nonce = self.nonce;
        self.send(ToPolicy::Ping { nonce });
        let mut batches = Vec::new();
        loop {
            match self.receive() {
                FromPolicy::Commands(batch) => batches.push(batch),
                FromPolicy::Pong { nonce: answered } if answered == nonce => return batches,
                other => panic!("the host sent {other:?} before its pong"),
            }
        }
    }

    /// Closes kokeWM's end: the host sends nothing more and exits 0.
    fn end(mut self) {
        self.stream
            .shutdown(Shutdown::Write)
            .expect("kokeWM's end shuts down");
        let mut rest = Vec::new();
        self.stream
            .read_to_end(&mut rest)
            .expect("the host closes its end");
        assert!(
            rest.is_empty(),
            "the host sent {rest:?} after kokeWM closed"
        );
        let pause = Duration::from_millis(10);
        let status = (0..PATIENCE.as_millis() / pause.as_millis())
            .find_map(|_| {
                let status = self.child.try_wait().expect("the host's status");
                if status.is_none() {
                    std::thread::sleep(pause);
                }
                status
            })
            .expect("the host exits");
        assert!(
            status.success(),
            "the host exits 0 once kokeWM closes: {status}"
        );
    }
}

/// Whether `command` declares a set kokeWM keeps for the policy (ADR-022 decision 15).
fn declares(command: &Command) -> bool {
    matches!(
        command,
        Command::ResetDeclarations
            | Command::SetBindings(_)
            | Command::SetAnimationRules(_)
            | Command::DeclareSnapZones(_)
            | Command::DeclareGroups(_)
    )
}

/// Checks a stage-2 session's opening `batches`: the first starts with `ResetDeclarations` and
/// holds every declaration of the opening (no input or frame comes between them in kokeWM).
fn opens_with_one_reset(batches: &[Vec<Command>]) {
    let Some((first, rest)) = batches.split_first() else {
        panic!("a stage-2 host opens its session with its declarations");
    };
    assert_eq!(
        first.first(),
        Some(&Command::ResetDeclarations),
        "a stage-2 host's opening starts with ResetDeclarations: {first:?}"
    );
    let late: Vec<&Command> = rest.iter().flatten().filter(|c| declares(c)).collect();
    assert!(
        late.is_empty(),
        "a stage-2 host declares in its opening's one batch: {late:?} came later"
    );
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            // The process this session started, by the pid it recorded.
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
