// SPDX-License-Identifier: GPL-3.0-or-later
//! The C# SDK and kokectl, as built, against the State behind its real agent socket: a grant
//! asked for, approved and presented, a click, a turn of the wheel and its return. A fixture stands for the
//! outputs, so nothing here needs a GPU, a desktop or this process's environment.
//!
//! Ignored because both clients are built outside of this crate. From the repository's root:
//! `cargo build -p kokectl`, then this crate's tests `interop` with `--ignored`.
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use calloop::EventLoop;
use wayland_client::protocol::wl_pointer::Axis;

use super::*;
use crate::app::agent_transport::AgentServer;
use crate::app::deferred::AppData;
use crate::testkit::client::SeatEvent;
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::BTN_LEFT;

/// A first `dotnet build` is slow.
const PATIENCE: Duration = Duration::from_secs(60);
const PUMP: Duration = Duration::from_millis(5);

impl AppData for Fixture {
    fn state_mut(&mut self) -> &mut State {
        Fixture::state_mut(self)
    }
}

fn repository() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().unwrap()
}

/// Shows the panels there are, and answers a request that is on every output with Allow.
fn present_and_allow(f: &mut Fixture, frame: &mut u64) {
    let outputs = f.output_ids();
    let s = f.state_mut();
    s.agent_tick();
    for id in outputs {
        if !s.agent_panels(id).is_empty() {
            *frame += 1;
            s.agent_submitted(id, FrameId(*frame));
            s.agent_shown(id, FrameId(*frame));
        }
    }
    if s.agent.pending.is_some() {
        s.agent_decide(s.agent_revision(), Decision::Allow);
    }
}

/// Runs the client `client` makes of a private directory and a window's identifier. It must
/// succeed, having clicked that window once, turned the wheel by two notches there and left
/// neither a grant nor a connection.
fn clicks_and_scrolls_once(client: impl FnOnce(&Path, &str) -> Command) {
    let dir = tempfile::tempdir_in(repository().join("target")).unwrap();
    let mut f = Fixture::new().unwrap();
    let mut app = f.connect().unwrap();
    f.map_toplevel(&mut app).unwrap();
    let s = f.state_mut();
    s.publish_toplevels();
    let list = s.toplevel_list();
    let window = list.identifier(list.list()[0].id).to_owned();

    let mut events: EventLoop<'static, Fixture> = EventLoop::try_new().unwrap();
    let mut server = AgentServer::private();
    server
        .open(&events.handle(), &dir.path().join("k.sock"))
        .unwrap();
    let mut child = client(dir.path(), &window)
        .env("KOKEWM_SOCKET", dir.path().join("k.sock"))
        .env("XDG_RUNTIME_DIR", dir.path())
        .env_remove("WAYLAND_DISPLAY")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let start = f.state().clock.now();
    let (mut frame, mut seen) = (0, Vec::new());
    let mut late = false;
    while !late && (child.try_wait().unwrap().is_none() || !f.state().agent.peers.is_empty()) {
        events.dispatch(Some(PUMP), &mut f).unwrap();
        present_and_allow(&mut f, &mut frame);
        f.roundtrip(&mut app).unwrap();
        seen.extend(app.take_seat_events());
        late = f.state().clock.now().saturating_duration_since(start) > PATIENCE;
    }
    if late {
        let _ = child.kill();
    }
    server.close(&events.handle());
    let output = child.wait_with_output().unwrap();
    assert!(!late && output.status.success(), "late: {late}, {output:?}");
    assert!(f.state().agent.active.is_empty());
    let buttons: Vec<_> = seen
        .iter()
        .filter_map(|e| match *e {
            SeatEvent::Button { button, pressed } => Some((button, pressed)),
            _ => None,
        })
        .collect();
    assert_eq!(buttons, [(BTN_LEFT, true), (BTN_LEFT, false)]);
    let notch = SeatEvent::AxisDiscrete(Axis::VerticalScroll, 1);
    assert_eq!(seen.iter().filter(|e| **e == notch).count(), 2, "{seen:?}");
}

#[test]
#[ignore = "builds and runs the C# SDK"]
fn the_sdk_uses_a_window_once_allowed() {
    const PROGRAM: &str = r#"
using Koke.Agent;
await using var agent = await KokeAgent.ConnectAsync(AgentEndpoint.Host());
await using (var input = await agent.RequestInputAsync(AgentTarget.Window(args[0]), SeatMode.Existing))
{
    await input.ClickAsync(new LogicalPoint(5, 5));
    await input.ScrollNotchesAsync(0, 1);
    await input.ScrollNotchesAtAsync(new LogicalPoint(6, 6), 0, 1);
    if ((await agent.GetStatusAsync()).Grants.Count != 1) return 3;
}
return (await agent.GetStatusAsync()).Grants.Count == 0 ? 0 : 4;
"#;
    clicks_and_scrolls_once(|dir, window| {
        let sdk = repository().join("sdk/Koke.Agent.Sdk/Koke.Agent.Sdk.csproj");
        let project = format!(
            r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <OutputType>Exe</OutputType>
    <TargetFramework>net11.0</TargetFramework>
    <ImplicitUsings>enable</ImplicitUsings>
  </PropertyGroup>
  <ItemGroup><ProjectReference Include="{}" /></ItemGroup>
</Project>"#,
            sdk.display()
        );
        std::fs::write(dir.join("Click.csproj"), project).unwrap();
        std::fs::write(dir.join("Program.cs"), PROGRAM).unwrap();
        let mut run = Command::new("dotnet");
        run.current_dir(dir)
            .args(["run", "--project", "Click.csproj", "--", window])
            .env("DOTNET_CLI_TELEMETRY_OPTOUT", "1")
            .env("MSBUILDDISABLENODEREUSE", "1");
        run
    });
}

#[test]
#[ignore = "runs kokectl, which another package builds"]
fn kokectl_uses_a_window_through_a_handle_once_allowed() {
    const SCRIPT: &str = r#"
set -eu
h=$("$1" agent open --window "$2" --input --seat existing)
"$1" agent wait "$h" --for active
"$1" agent status "$h" | grep -q active
"$1" agent click "$h" 5 5
"$1" agent scroll "$h" 6 6 0 2 --notches
"$1" agent close "$h"
! "$1" agent status "$h"
"#;
    // Beside target/PROFILE/deps, where this test is.
    let test = std::env::current_exe().unwrap();
    let kokectl = test.ancestors().nth(2).unwrap().join("kokectl");
    assert!(kokectl.exists(), "cargo build -p kokectl comes first");
    clicks_and_scrolls_once(|_, window| {
        let mut run = Command::new("sh");
        run.args(["-c", SCRIPT, "sh"]).arg(&kokectl).arg(window);
        run
    });
}
