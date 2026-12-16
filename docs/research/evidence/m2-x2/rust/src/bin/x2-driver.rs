//! Spike X2 driver: plays the compositor against the C# host and measures the wire.
//!
//!   x2-driver rtt [--scenario ping|manage|full-state] [--rounds N] [--gap-us G] [--windows W]
//!                 [--prime PINGS] [--transport fd|path] -- HOST_COMMAND...
//!   x2-driver startup [--runs N] [--hello-only] [--transport fd|path] -- HOST_COMMAND...

use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::{Child, Command, ExitStatus};
use std::time::{Duration, Instant};

use prost::Message;
use x2_wire::frame::{DEFAULT_MAX_FRAME, FrameDecoder, encode_frame};
use x2_wire::pb::{self, from_policy, reply, request, to_policy};
use x2_wire::stats::{Summary, summarize};

const PROTOCOL_VERSION: u32 = 1;
const IO_TIMEOUT: Duration = Duration::from_secs(10);
const RUN_DIR: &str = "~/git/kokeWM/target/m2-x2/run";

#[derive(Clone, Copy, PartialEq)]
enum Transport {
    Fd,
    Path,
}

#[derive(Clone, Copy, PartialEq)]
enum Scenario {
    Ping,
    Manage,
    FullState,
}

struct Args {
    command: String,
    scenario: Scenario,
    rounds: usize,
    gap: Duration,
    windows: u32,
    transport: Transport,
    runs: usize,
    hello_only: bool,
    prime: u64,
    host: Vec<String>,
}

fn parse_args() -> Result<Args, String> {
    let mut it = std::env::args().skip(1);
    let command = it.next().ok_or("missing command (rtt | startup)")?;
    let mut a = Args {
        command,
        scenario: Scenario::Manage,
        rounds: 10_000,
        gap: Duration::ZERO,
        windows: 64,
        transport: Transport::Fd,
        runs: 20,
        hello_only: false,
        prime: 0,
        host: Vec::new(),
    };
    while let Some(arg) = it.next() {
        let mut value = || it.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--scenario" => {
                a.scenario = match value()?.as_str() {
                    "ping" => Scenario::Ping,
                    "manage" => Scenario::Manage,
                    "full-state" => Scenario::FullState,
                    s => return Err(format!("unknown scenario {s}")),
                }
            }
            "--rounds" => a.rounds = value()?.parse().map_err(|e| format!("--rounds: {e}"))?,
            "--gap-us" => {
                a.gap =
                    Duration::from_micros(value()?.parse().map_err(|e| format!("--gap-us: {e}"))?)
            }
            "--windows" => a.windows = value()?.parse().map_err(|e| format!("--windows: {e}"))?,
            "--runs" => a.runs = value()?.parse().map_err(|e| format!("--runs: {e}"))?,
            "--transport" => {
                a.transport = match value()?.as_str() {
                    "fd" => Transport::Fd,
                    "path" => Transport::Path,
                    s => return Err(format!("unknown transport {s}")),
                }
            }
            "--hello-only" => a.hello_only = true,
            "--prime" => a.prime = value()?.parse().map_err(|e| format!("--prime: {e}"))?,
            "--" => {
                a.host = it.by_ref().collect();
                break;
            }
            s => return Err(format!("unknown argument {s}")),
        }
    }
    if a.host.is_empty() {
        return Err("missing `-- HOST_COMMAND...`".into());
    }
    Ok(a)
}

/// A running host and the compositor's end of its connection.
struct Peer {
    child: Child,
    stream: UnixStream,
    decoder: FrameDecoder,
    out: Vec<u8>,
}

impl Peer {
    /// Spawns the host and connects to it; `started` is taken just before the spawn.
    fn spawn(host: &[String], transport: Transport) -> io::Result<(Self, Instant)> {
        let mut cmd = Command::new(&host[0]);
        cmd.args(&host[1..]);
        let (started, child, stream) = match transport {
            Transport::Fd => {
                let (ours, theirs) = UnixStream::pair()?;
                rustix::io::fcntl_setfd(&theirs, rustix::io::FdFlags::empty())?;
                cmd.env("KOKE_POLICY_FD", theirs.as_raw_fd().to_string());
                let started = Instant::now();
                let child = cmd.spawn()?;
                drop(theirs);
                (started, child, ours)
            }
            Transport::Path => {
                std::fs::create_dir_all(RUN_DIR)?;
                let path = format!("{RUN_DIR}/x2-{}.sock", std::process::id());
                let _ = std::fs::remove_file(&path);
                let listener = UnixListener::bind(&path)?;
                listener.set_nonblocking(true)?;
                cmd.args(["--socket", &path]);
                let started = Instant::now();
                let mut child = cmd.spawn()?;
                let stream = loop {
                    match listener.accept() {
                        Ok((s, _)) => break s,
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                            if let Some(status) = child.try_wait()? {
                                return Err(io::Error::other(format!(
                                    "host exited before connecting: {status}"
                                )));
                            }
                            if started.elapsed() > IO_TIMEOUT {
                                child.kill()?;
                                child.wait()?;
                                return Err(io::Error::other("host did not connect"));
                            }
                            std::thread::sleep(Duration::from_micros(50));
                        }
                        Err(e) => return Err(e),
                    }
                };
                std::fs::remove_file(&path)?;
                stream.set_nonblocking(false)?;
                (started, child, stream)
            }
        };
        stream.set_read_timeout(Some(IO_TIMEOUT))?;
        let peer = Peer {
            child,
            stream,
            decoder: FrameDecoder::new(DEFAULT_MAX_FRAME),
            out: Vec::with_capacity(64 * 1024),
        };
        Ok((peer, started))
    }

    fn send(&mut self, msg: &pb::ToPolicy) -> io::Result<()> {
        self.out.clear();
        encode_frame(msg, &mut self.out);
        self.stream.write_all(&self.out)
    }

    fn recv(&mut self) -> io::Result<pb::FromPolicy> {
        let mut chunk = [0u8; 64 * 1024];
        loop {
            match self.decoder.next_frame() {
                Ok(Some(body)) => return pb::FromPolicy::decode(body).map_err(io::Error::other),
                Ok(None) => {}
                Err(e) => return Err(io::Error::other(format!("{e:?}"))),
            }
            let n = self.stream.read(&mut chunk)?;
            if n == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "host closed the connection",
                ));
            }
            self.decoder.push(&chunk[..n]);
        }
    }

    fn expect_hello(&mut self) -> io::Result<()> {
        match self.recv()?.msg {
            Some(from_policy::Msg::Hello(h)) if h.protocol_version == PROTOCOL_VERSION => Ok(()),
            other => Err(io::Error::other(format!("expected Hello, got {other:?}"))),
        }
    }

    fn welcome(&mut self) -> io::Result<()> {
        self.send(&pb::ToPolicy {
            msg: Some(to_policy::Msg::Welcome(pb::Welcome {
                protocol_version: PROTOCOL_VERSION,
            })),
        })
    }

    /// Closes the connection and waits for the host to exit on its own.
    fn finish(self) -> io::Result<ExitStatus> {
        let Peer {
            mut child, stream, ..
        } = self;
        drop(stream);
        let deadline = Instant::now() + IO_TIMEOUT;
        loop {
            if let Some(status) = child.try_wait()? {
                return Ok(status);
            }
            if Instant::now() > deadline {
                child.kill()?;
                child.wait()?;
                return Err(io::Error::other(
                    "host did not exit after the connection closed",
                ));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

fn id(index: u32, generation: u32) -> pb::PolicyWindowId {
    pb::PolicyWindowId { index, generation }
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> pb::Rect {
    pb::Rect {
        x,
        y,
        width,
        height,
    }
}

fn world(windows: u32) -> pb::World {
    let outputs = [
        ("DP-2", 0.0, 2560.0),
        ("DP-1", 2560.0, 1920.0),
        ("HDMI-A-2", 4480.0, 1920.0),
    ]
    .iter()
    .map(|&(name, x, w)| pb::OutputInfo {
        name: name.into(),
        logical: Some(rect(x, 0.0, w, 1440.0)),
        scale120: 180,
    })
    .collect();
    let windows: Vec<pb::WindowInfo> = (0..windows)
        .map(|i| pb::WindowInfo {
            id: Some(id(i, 1)),
            app_id: format!("org.example.App{}", i % 7),
            title: format!("Document {i} - Some Editor"),
            geometry: Some(rect(f64::from(i) * 13.0, f64::from(i) * 7.0, 1200.0, 800.0)),
            minimized: i % 11 == 0,
            hidden_by_policy: false,
        })
        .collect();
    pb::World {
        serial: 1,
        outputs,
        stack: windows.iter().filter_map(|w| w.id).collect(),
        window_focus: windows.last().and_then(|w| w.id),
        windows,
        keyboard_owner_kind: pb::OwnerKind::Window as i32,
        pointer_x: 100.5,
        pointer_y: 200.25,
    }
}

fn message(scenario: Scenario, seq: u64, template: &pb::World) -> pb::ToPolicy {
    let msg = match scenario {
        Scenario::Ping => to_policy::Msg::Ping(pb::Ping { nonce: seq }),
        Scenario::Manage => to_policy::Msg::Request(pb::Request {
            seq,
            budget_ms: 100,
            kind: Some(request::Kind::Manage(pb::Manage {
                id: Some(id((seq % 1000) as u32, (seq / 1000) as u32 + 1)),
                hints: Some(pb::ManageHints {
                    app_id: "org.example.App".into(),
                    title: format!("Window {seq}"),
                    parent: None,
                    min_width: 100.0,
                    min_height: 100.0,
                }),
            })),
        }),
        Scenario::FullState => to_policy::Msg::FullState(pb::FullState {
            seq,
            world: Some(pb::World {
                serial: seq,
                ..template.clone()
            }),
        }),
    };
    pb::ToPolicy { msg: Some(msg) }
}

/// The reply the C# `SpikePolicy` must give.
fn expected(sent: &pb::ToPolicy) -> pb::FromPolicy {
    let msg = match sent.msg.as_ref().expect("sent a message") {
        to_policy::Msg::Ping(p) => from_policy::Msg::Pong(pb::Pong { nonce: p.nonce }),
        to_policy::Msg::Request(r) => {
            let Some(request::Kind::Manage(m)) = &r.kind else {
                unreachable!("the driver sends Manage requests only")
            };
            let wid = m.id.unwrap_or_default();
            from_policy::Msg::Reply(pb::Reply {
                seq: r.seq,
                kind: Some(reply::Kind::Manage(pb::ManageReply {
                    rect: Some(rect(
                        f64::from(wid.index) * 10.0,
                        f64::from(wid.generation) * 10.0,
                        640.0,
                        480.0,
                    )),
                    focus: true,
                    decoration: pb::DecorationMode::Client as i32,
                })),
            })
        }
        to_policy::Msg::FullState(f) => {
            let commands = f
                .world
                .as_ref()
                .map(|w| &w.windows[..w.windows.len().min(4)])
                .unwrap_or_default()
                .iter()
                .map(|w| {
                    let g = w.geometry.unwrap_or_default();
                    pb::Command {
                        kind: Some(pb::command::Kind::Place(pb::Place {
                            id: w.id,
                            rect: Some(rect(g.x + 1.0, g.y + 1.0, g.width, g.height)),
                        })),
                    }
                })
                .collect();
            from_policy::Msg::Reply(pb::Reply {
                seq: f.seq,
                kind: Some(reply::Kind::Commands(pb::Commands { commands })),
            })
        }
        to_policy::Msg::Welcome(_) => unreachable!("not a round trip"),
    };
    pb::FromPolicy { msg: Some(msg) }
}

fn us(ns: u64) -> String {
    format!("{:.1}", ns as f64 / 1000.0)
}

fn ms(ns: u64) -> String {
    format!("{:.1}", ns as f64 / 1e6)
}

fn line(s: &Summary, unit: fn(u64) -> String) -> String {
    format!(
        "n={} min={} p50={} p90={} p99={} p99.9={} max={} mean={}",
        s.n,
        unit(s.min),
        unit(s.p50),
        unit(s.p90),
        unit(s.p99),
        unit(s.p999),
        unit(s.max),
        unit(s.mean as u64)
    )
}

fn rtt(a: &Args) -> io::Result<()> {
    let template = world(a.windows);
    let (mut peer, started) = Peer::spawn(&a.host, a.transport)?;
    peer.expect_hello()?;
    let hello = started.elapsed();
    peer.welcome()?;
    for nonce in 0..a.prime {
        let ping = pb::ToPolicy {
            msg: Some(to_policy::Msg::Ping(pb::Ping { nonce })),
        };
        peer.send(&ping)?;
        if peer.recv()? != expected(&ping) {
            return Err(io::Error::other("wrong Pong"));
        }
    }
    let primed = started.elapsed();
    let mut lat = Vec::with_capacity(a.rounds);
    let (mut req_bytes, mut reply_bytes) = (0, 0);
    for i in 0..a.rounds {
        let msg = message(a.scenario, i as u64 + 1, &template);
        let want = expected(&msg);
        if !a.gap.is_zero() {
            std::thread::sleep(a.gap);
        }
        let t = Instant::now();
        peer.send(&msg)?;
        let got = peer.recv()?;
        lat.push(t.elapsed().as_nanos() as u64);
        if got != want {
            return Err(io::Error::other(format!(
                "round {i}: got {got:?}, want {want:?}"
            )));
        }
        req_bytes = msg.encoded_len();
        reply_bytes = got.encoded_len();
    }
    let first: Vec<String> = lat.iter().take(10).map(|&ns| us(ns)).collect();
    let host_mem = host_memory(peer.child.id());
    let status = peer.finish()?;
    let all = summarize(&mut lat.clone());
    let warm_from = if lat.len() > 100 { 100 } else { 0 };
    let warm = summarize(&mut lat[warm_from..].to_vec());
    println!(
        "rtt scenario={} transport={} gap_us={} prime={} req_bytes={req_bytes} reply_bytes={reply_bytes} hello_ms={:.1} primed_ms={:.1} host_exit={status}",
        match a.scenario {
            Scenario::Ping => "ping",
            Scenario::Manage => "manage",
            Scenario::FullState => "full-state",
        },
        if a.transport == Transport::Fd {
            "fd"
        } else {
            "path"
        },
        a.gap.as_micros(),
        a.prime,
        hello.as_secs_f64() * 1e3,
        primed.as_secs_f64() * 1e3,
    );
    println!("  all (us):        {}", line(&all, us));
    println!("  after 100 (us):  {}", line(&warm, us));
    println!("  first 10 (us):   [{}]", first.join(", "));
    println!("  host at the end: {host_mem}");
    Ok(())
}

/// VmRSS, VmHWM and the thread count of a live process, from /proc.
fn host_memory(pid: u32) -> String {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    status
        .lines()
        .filter(|l| l.starts_with("VmRSS") || l.starts_with("VmHWM") || l.starts_with("Threads"))
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join(", ")
}

fn startup(a: &Args) -> io::Result<()> {
    let (mut hello, mut ready) = (Vec::new(), Vec::new());
    for _ in 0..a.runs {
        let (mut peer, started) = Peer::spawn(&a.host, a.transport)?;
        peer.expect_hello()?;
        hello.push(started.elapsed().as_nanos() as u64);
        if !a.hello_only {
            peer.welcome()?;
            let ping = pb::ToPolicy {
                msg: Some(to_policy::Msg::Ping(pb::Ping { nonce: 42 })),
            };
            peer.send(&ping)?;
            if peer.recv()? != expected(&ping) {
                return Err(io::Error::other("wrong Pong"));
            }
            ready.push(started.elapsed().as_nanos() as u64);
        }
        let status = peer.finish()?;
        if !status.success() {
            return Err(io::Error::other(format!("host exited with {status}")));
        }
    }
    println!(
        "startup transport={} runs={} host={:?}",
        if a.transport == Transport::Fd {
            "fd"
        } else {
            "path"
        },
        a.runs,
        a.host
    );
    println!(
        "  spawn -> Hello (ms):         {}",
        line(&summarize(&mut hello), ms)
    );
    if !ready.is_empty() {
        println!(
            "  spawn -> first Pong (ms):    {}",
            line(&summarize(&mut ready), ms)
        );
    }
    Ok(())
}

fn main() {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("x2-driver: {e}");
            std::process::exit(2);
        }
    };
    let result = match args.command.as_str() {
        "rtt" => rtt(&args),
        "startup" => startup(&args),
        c => {
            eprintln!("x2-driver: unknown command {c}");
            std::process::exit(2);
        }
    };
    if let Err(e) = result {
        eprintln!("x2-driver: {e}");
        std::process::exit(1);
    }
}
