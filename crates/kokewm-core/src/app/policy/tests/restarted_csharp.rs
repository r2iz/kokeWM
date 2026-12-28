// SPDX-License-Identifier: GPL-3.0-or-later
//! E2e of a restart of the policy the user asks for (issue #65), under a window whose title a
//! rule hides (ADR-045): kokeWM with the C# launcher (policy/Koke.Policy.Launcher, which
//! scripts/check-cs.sh builds and names in `KOKE_TEST_POLICY_HOST`), told its places as the
//! runtime tells them. The source hangs once and is put aside, and its window maps under the host
//! kokeWM starts by itself. It is called something else while no host runs. The host of the
//! restart opens on a generation of its own and swaps the source in: the source's bar says what
//! the window is called now, goes by no name of before, and follows it into and out of the rule.

use std::ffi::{OsStr, OsString};
use std::os::fd::OwnedFd;
use std::sync::Arc;
use std::time::Duration;

use koke_time::{ManualClock, MonoTime};
use koke_ui::{Content, Text};
use nix::sys::signal::{Signal, kill};
use nix::sys::wait::waitpid;
use nix::unistd::Pid;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use tempfile::TempDir;

use super::super::remote::{ConnectionId, POLICY_FD_ENV, RemoteLimits};
use crate::app::dirs::{Dirs, InstallLayout};
use crate::app::launch::{self, ClientEnv, Link};
use crate::app::policy_host::{PolicyHost, policy_host};
use crate::config::{ModContext, PolicyConfig};
use crate::testkit::client::{ClientToplevel, DecorationMode, ShmContents, TestClient};
use crate::testkit::fixture::Fixture;
use crate::wm::WindowId;

/// The variable that names the launcher's dll.
const LAUNCHER: &str = "KOKE_TEST_POLICY_HOST";
/// How many rounds of 50 ms a host may take to get somewhere (Roslyn's first compilation takes
/// some seconds in a debug build).
const ROUNDS: usize = 1200;
const APP: &str = "org.example.Browser";
const HIDES_BANK: &str = "[[capture.hide]]\ntitle = \"Bank\"\n";

/// A policy that hangs the first time it is tried. Its bar says what the focused window is
/// called, which it reads past the states it is made ahead for: in the window's rebuild alone.
fn hangs_once(flag: &str) -> String {
    format!(
        r#"using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;

public static class HangsOnce
{{
    const string Flag = @"{flag}";

    [PolicyEntry]
    public static IPolicy Create(PolicyContext context)
    {{
        if (!File.Exists(Flag))
        {{
            File.WriteAllText(Flag, "");
            Thread.Sleep(Timeout.Infinite);
        }}
        return new PolicyBuilder(context).Decorate(new Called()).Build();
    }}
}}

sealed class Called : DecorationComponent
{{
    protected override Insets Insets(DecorationState state) => new(top: 28);

    protected override Node Build(DecorationState state)
    {{
        bool[] before =
        [
            state.Hovered, state.Pressed, state.Maximized, state.Fullscreen,
            state.SnappedLeft, state.SnappedRight, state.SnappedTop, state.SnappedBottom,
        ];
        return new Column
        {{
            Children =
            [
                new Text(state.Focused ? $"called {{state.Title}}" : "-") {{ Key = "title", Opacity = before.Any(on => on) ? 0.5f : 1 }},
                new ClientArea(),
            ],
        }};
    }}
}}
"#
    )
}

/// A host that runs, and kokeWM's end of its connection.
struct Running {
    pid: Pid,
    conn: ConnectionId,
    watch: OwnedFd,
}

/// kokeWM and its client's only window, with the hosts one after another.
struct Session {
    fixture: Fixture,
    client: TestClient,
    toplevel: ClientToplevel,
    host: PolicyHost,
    running: Option<Running>,
    /// The configuration, the policy's source and its places.
    _dir: TempDir,
}

impl Session {
    /// A session whose first host runs, and whose window has not mapped.
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("a directory");
        let path = |name: &str| dir.path().join(name);
        std::fs::write(path("config.toml"), HIDES_BANK).expect("the configuration");
        std::fs::create_dir(path("policy")).expect("the policy's directory");
        let source = hangs_once(path("hung").to_str().expect("a UTF-8 path"));
        std::fs::write(path("policy/Policy.cs"), source).expect("the source");
        let dirs = Dirs {
            config: Some(dir.path().to_owned()),
            state: Some(path("state")),
            cache: Some(path("cache")),
            runtime: Some(path("runtime")),
            layout: InstallLayout::default(),
        };
        let dll = std::env::var(LAUNCHER).expect("KOKE_TEST_POLICY_HOST names the launcher's dll");
        let config = PolicyConfig {
            host: Some(vec!["dotnet".into(), dll]),
            ..PolicyConfig::default()
        };
        let host = policy_host(&config, &dirs, OsStr::new("wayland-test"))
            .expect("a host's places")
            .expect("a host");
        let mut fixture = Fixture::new().expect("a fixture");
        let state = fixture.state_mut();
        // The policy's times are the test's: a slow start of .NET misses no handshake.
        let clock = ManualClock::new(MonoTime::from_since_origin(Duration::from_secs(1)));
        state.policy.use_clock(Arc::new(clock));
        state.policy.use_remote_limits(RemoteLimits::default());
        state.start_config(Some(dir.path().to_owned()), ModContext::Tty);
        assert!(state.config_load().refused.is_none());
        let mut client = fixture.connect().expect("a client");
        let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
        let mut session = Self {
            fixture,
            client,
            toplevel,
            host,
            running: None,
            _dir: dir,
        };
        session.starts(false);
        session
    }

    /// A host starts, as kokeWM starts one by itself or for a restart `asked` for.
    fn starts(&mut self, asked: bool) {
        let mut env = ClientEnv::from_host(std::env::vars_os(), OsStr::new("kokewm-test-absent"));
        let diagnostics = ("DOTNET_EnableDiagnostics".into(), "0".into());
        let own: Vec<(OsString, OsString)> = std::env::var_os("TMPDIR")
            .map(|tmp| ("TMPDIR".into(), tmp))
            .into_iter()
            .chain([diagnostics])
            .chain(self.host.vars.clone())
            .chain(self.host.restart_vars.iter().filter(|_| asked).cloned())
            .collect();
        for (key, value) in own {
            env.set(key, value);
        }
        let link = Link::Channel(POLICY_FD_ENV);
        let mut started = launch::start(&self.host.argv, &env, link).expect("started");
        let stream = started.socket.take().expect("its channel");
        let watch = OwnedFd::from(stream.try_clone().expect("a copy"));
        let conn = (self.fixture.state_mut().connect_policy(stream)).expect("connected");
        self.running = Some(Running {
            pid: started.pid,
            conn,
            watch,
        });
    }

    /// Lets kokeWM, the client and the host run for a round; whether the host's connection is
    /// open.
    fn round(&mut self) -> bool {
        let clients = &mut [&mut self.client];
        self.fixture.settle(clients).expect("settled");
        let running = self.running.as_ref().expect("a host");
        let mut fds = [PollFd::new(&running.watch, PollFlags::IN)];
        let patience = Timespec {
            tv_sec: 0,
            tv_nsec: 50_000_000,
        };
        let state = self.fixture.state_mut();
        let ready = poll(&mut fds, Some(&patience)).expect("a poll") > 0;
        (!ready || state.policy_readable(running.conn)) && state.policy_writable(running.conn)
    }

    /// Runs until `done` holds, the host going on.
    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        for _ in 0..ROUNDS {
            assert!(self.round(), "the host went before {what}");
            if done(self) {
                return;
            }
        }
        panic!("the host never got to {what}: {:?}", self.bar());
    }

    /// The host goes, by itself or as a restart ends it.
    fn goes(&mut self) {
        let gone = (0..ROUNDS).any(|_| !self.round());
        assert!(gone, "the host went on");
        self.close();
    }

    fn close(&mut self) {
        let Some(Running { pid, conn, .. }) = self.running.take() else {
            return;
        };
        self.fixture.state_mut().close_policy(conn);
        waitpid(pid, None).expect("its end");
    }

    /// The window is called `title`.
    fn says(&mut self, title: &str) {
        self.client.set_title(self.toplevel, title).expect("said");
        self.client
            .attach_shm(self.toplevel, ShmContents::Zero)
            .expect("new contents");
        let clients = &mut [&mut self.client];
        self.fixture.settle(clients).expect("settled");
    }

    /// The window maps, titled `title`, the host placing it.
    fn maps(&mut self, title: &str) {
        let (client, toplevel) = (&mut self.client, self.toplevel);
        (client.decorate(toplevel, Some(DecorationMode::Server))).expect("a decoration");
        client.set_app_id(toplevel, APP).expect("an app id");
        client.set_title(toplevel, title).expect("a title");
        client.commit(toplevel).expect("the initial commit");
        self.until("the first configure", |s| {
            !s.client.configures(s.toplevel).is_empty()
        });
        self.client
            .ack_configure_and_attach_shm(toplevel, ShmContents::Zero)
            .expect("mapped");
        self.until("the window's decoration", |s| s.bar().is_some());
    }

    fn window(&self) -> Option<WindowId> {
        self.fixture
            .state()
            .windows()
            .iter()
            .map(|(id, _)| id)
            .next()
    }

    /// What the window's bar says in its texts, and the titles it goes by.
    fn bar(&self) -> Option<(String, Vec<String>)> {
        let state = self.fixture.state();
        let revision = state
            .decoration_drawn(self.window()?, MonoTime::ORIGIN)?
            .revision;
        let texts = revision.tree().walk().filter_map(|visit| {
            let Content::Text(Text::Literal(said)) = &visit.node.content else {
                return None;
            };
            Some(said.clone())
        });
        let names = revision.names().iter().map(|names| {
            assert!(!names.are_lost(), "it goes by names kokeWM knows");
            names.title.clone()
        });
        Some((texts.collect(), names.collect()))
    }

    /// Whether the rules hide the window's contents, and its bar's texts.
    fn hidden(&self) -> (bool, bool) {
        let state = self.fixture.state();
        let id = self.window().expect("a window");
        let drawn = state.decoration_drawn(id, MonoTime::ORIGIN);
        let names = drawn.expect("decorated").revision.names();
        let texts = state.config().capture.hides_contents(names.iter());
        (state.window_hidden(id).is_some(), texts.is_some())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.close();
    }
}

#[test]
#[ignore = "needs the C# launcher: scripts/check-cs.sh builds it and runs this test"]
fn a_source_a_restart_brings_back_reads_what_its_window_is_called_now() {
    let mut session = Session::new();
    session.goes();
    session.starts(false);
    session.until("its hello", |s| s.fixture.state().policy_answering());
    session.maps("Bank");
    assert_eq!(session.hidden(), (true, true));

    let pid = session.running.as_ref().expect("a host").pid;
    kill(pid, Signal::SIGTERM).expect("asked to end");
    session.goes();
    session.says("News");
    session.starts(true);
    for (title, hides) in [("News", false), ("Bank", true), ("Weather", false)] {
        session.says(title);
        let named = Some((format!("called {title}"), vec![title.to_owned()]));
        session.until(title, |s| s.bar() == named);
        assert_eq!(session.hidden(), (hides, hides), "{title}");
    }
}
