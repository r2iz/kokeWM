// SPDX-License-Identifier: GPL-3.0-or-later
//! E2e (m3-plan H4, H5): the C# policy host that builds a policy's source
//! (Koke.Policy.Launcher, which scripts/check-cs.sh builds and names in
//! `KOKE_TEST_POLICY_HOST`) supervised as the runtime supervises it, with sources that end it
//! in the ways its markers and its exit codes are for. None of them reaches the supervisor's
//! GiveUp: a source that hangs, exits 0 or overflows its stack is put aside, and the next
//! host serves without it; a source that takes the host past its memory limit is put aside
//! too, and the host's restart for it is no failure; a session that ends while a source is
//! on trial does not put it aside. Told its places as the runtime tells them
//! (`app::policy_host`), the host builds each save of its source and says so in its status
//! file, and a restart the user asks for tries a source put aside again (issue #65).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use nix::unistd::Pid;
use tempfile::TempDir;

use std::ffi::OsStr;

use super::{Harness, POLICY, host_exit};
use crate::app::client::ClientCaps;
use crate::app::dirs::{Dirs, InstallLayout};
use crate::app::launch::test_child::Mode;
use crate::app::policy::remote::POLICY_FD_ENV;
use crate::app::policy_host::{launcher_argv, policy_host};
use crate::app::services::{ServiceHost as _, ServiceLink, ServiceSpec};
use crate::app::supervisor::RestartMode;
use crate::config::PolicyConfig;

/// The variable that names the launcher's dll.
const LAUNCHER: &str = "KOKE_TEST_POLICY_HOST";
/// How long a host may take to start, compile a source (Roslyn's first compilation takes some
/// seconds in a debug build) and end.
const PATIENCE: Duration = Duration::from_secs(60);

/// A launcher's places: the policy's source, its state and its cache.
struct Places {
    dir: TempDir,
    state: PathBuf,
}

impl Places {
    /// The places of a source of one file, `text`, under the gates' temporary directory.
    fn of(text: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("policy");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("Policy.cs"), text).unwrap();
        let state = dir.path().join("state");
        Self { dir, state }
    }

    /// The places of a session's host (`app::policy_host`), whose configuration directory holds
    /// a source of one file, `text`, and the session's supervised launcher.
    fn of_session(text: &str) -> (Self, Harness) {
        let mut places = Self::of(text);
        let dirs = Dirs {
            config: Some(places.dir.path().to_owned()),
            state: Some(places.path("state")),
            cache: Some(places.path("cache")),
            runtime: Some(places.path("runtime")),
            layout: InstallLayout::default(),
        };
        places.state = places.path("state/policy");
        let dll = std::env::var(LAUNCHER).expect("KOKE_TEST_POLICY_HOST names the launcher's dll");
        let config = PolicyConfig {
            host: Some(vec!["dotnet".into(), dll]),
            ..PolicyConfig::default()
        };
        let host = policy_host(&config, &dirs, OsStr::new("wayland-test"))
            .unwrap()
            .expect("a host");
        let env = [("DOTNET_EnableDiagnostics".into(), "0".into())]
            .into_iter()
            .chain(std::env::var_os("TMPDIR").map(|tmp| ("TMPDIR".into(), tmp)));
        let mut harness = Harness::with_vars(Mode::Wait, ClientCaps::NONE, env);
        let spec = ServiceSpec {
            argv: host.argv,
            restart: RestartMode::Eager,
            link: ServiceLink::Channel { env: POLICY_FD_ENV },
            sockets: Vec::new(),
            check: None,
            vars: host.vars,
            restart_vars: host.restart_vars,
            exit: host_exit,
        };
        harness
            .services()
            .add(&mut harness.host, POLICY, spec)
            .unwrap();
        (places, harness)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// The markers' lines (ADR-023 decision 8), as the host left them.
    fn markers(&self) -> Vec<String> {
        std::fs::read_to_string(self.state.join("state"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn vars(&self) -> Vec<(OsString, OsString)> {
        [
            ("KOKE_POLICY_SOURCE", "policy"),
            ("KOKE_POLICY_STATE", "state"),
            ("KOKE_POLICY_CACHE", "cache"),
        ]
        .into_iter()
        .map(|(key, name)| (key.into(), self.path(name).into_os_string()))
        .chain([
            // .NET's diagnostics would make a socket in the temporary directory.
            ("DOTNET_EnableDiagnostics".into(), "0".into()),
        ])
        .chain(std::env::var_os("TMPDIR").map(|tmp| ("TMPDIR".into(), tmp)))
        .collect()
    }
}

/// The launcher supervised as the runtime supervises the policy host, with `places`.
fn launcher(places: &Places) -> Harness {
    let dll = std::env::var(LAUNCHER).expect("KOKE_TEST_POLICY_HOST names the launcher's dll");
    let mut harness = Harness::with_vars(Mode::Wait, ClientCaps::NONE, places.vars());
    let link = ServiceLink::Channel { env: POLICY_FD_ENV };
    harness.add_program(POLICY, RestartMode::Eager, link, vec!["dotnet".into(), dll]);
    harness
}

/// A policy's source whose entry runs `body`, beside `members` (C#, with the SDK's global
/// usings).
fn source(class: &str, body: &str, members: &str) -> String {
    format!(
        "using Koke.Policy.Sdk;\n\
         public static class {class}\n{{\n\
         [PolicyEntry]\n\
         public static IPolicy Create(PolicyContext context)\n{{\n{body}\n}}\n\
         {members}\n}}\n"
    )
}

/// Pumps until a host other than `first` says hello: the next one serves.
fn next_host_serves(harness: &mut Harness, first: Pid) {
    harness.pump_within(PATIENCE, "no next host served", |h| {
        h.pid(POLICY).is_some_and(|pid| pid != first) && h.host.state.policy_answering()
    });
}

/// A source that ends the host as its entry runs (`body`): the host fails once, the next one
/// serves with the source put aside, and the supervisor is far from giving up.
fn a_source_that_ends_the_host_is_put_aside(class: &str, body: &str, members: &str) {
    let places = Places::of(&source(class, body, members));
    let mut harness = launcher(&places);
    let first = harness.pid(POLICY).expect("started at once");
    next_host_serves(&mut harness, first);
    let services = harness.host.services().unwrap();
    assert_eq!(services.failures(POLICY), 1);
    let markers = places.markers();
    assert!(
        markers.iter().any(|line| line.starts_with("quarantined ")),
        "the source is put aside: {markers:?}"
    );
    harness.pump_for(Duration::from_secs(2));
    assert!(
        harness.host.state.policy_answering(),
        "the next host serves on"
    );
    assert_eq!(harness.host.services().unwrap().failures(POLICY), 1);
}

#[test]
#[ignore = "needs the C# launcher: scripts/check-cs.sh builds it and runs this test"]
fn a_source_that_hangs_is_caught_and_put_aside() {
    a_source_that_ends_the_host_is_put_aside(
        "Hangs",
        "Thread.Sleep(Timeout.Infinite);\nreturn null!;",
        "",
    );
}

#[test]
#[ignore = "needs the C# launcher: scripts/check-cs.sh builds it and runs this test"]
fn a_source_that_exits_0_is_put_aside() {
    a_source_that_ends_the_host_is_put_aside("Exits", "Environment.Exit(0);\nreturn null!;", "");
}

#[test]
#[ignore = "needs the C# launcher: scripts/check-cs.sh builds it and runs this test"]
fn a_source_that_overflows_its_stack_is_put_aside() {
    a_source_that_ends_the_host_is_put_aside(
        "Overflows",
        "Down(0);\nreturn null!;",
        "static int Down(int n) => Down(n + 1) + 1;",
    );
}

/// A host that a source took past its memory limit (300 MiB, ADR-023 decision 11) as it was
/// swapped in ends with 75, and is started again at once: no failure. The source failed its
/// trial and is put aside (CP-M3-1b), so that the next host serves without it, and no
/// restart for it follows (before, every next host swapped it in and ended again, until the
/// fourth restart within 10 min was a failure and the fifth failure gave up).
#[test]
#[ignore = "needs the C# launcher: scripts/check-cs.sh builds it and runs this test"]
fn a_source_that_outgrew_the_memory_is_put_aside_without_a_failure() {
    let places = Places::of(&source(
        "Hog",
        "Held = new byte[400 << 20];\n\
         for (int i = 0; i < Held.Length; i += 4096) Held[i] = 1;\n\
         return new PolicyBuilder().Build();",
        "static byte[]? Held;",
    ));
    let mut harness = launcher(&places);
    let first = harness.pid(POLICY).expect("started at once");
    next_host_serves(&mut harness, first);
    let second = harness.pid(POLICY).expect("the next host");
    let markers = places.markers();
    assert!(
        markers.iter().any(|line| line.starts_with("quarantined ")),
        "the source is put aside: {markers:?}"
    );
    harness.pump_for(Duration::from_secs(3));
    assert_eq!(harness.pid(POLICY), Some(second), "no restart follows");
    assert_eq!(harness.host.services().unwrap().failures(POLICY), 0);
}

/// Restarts the policy host as `kokectl policy restart` does, and pumps until the next one runs;
/// returns its pid.
fn restart(harness: &mut Harness) -> Pid {
    let before = harness.pid(POLICY);
    harness
        .services()
        .restart(&mut harness.host, POLICY)
        .unwrap();
    harness.pump_within(PATIENCE, "the restart started no host", |h| {
        h.pid(POLICY).is_some_and(|pid| Some(pid) != before)
    });
    harness.pid(POLICY).unwrap()
}

/// The hash of the source of `places` that is put aside.
fn put_aside(places: &Places) -> Option<String> {
    places
        .markers()
        .iter()
        .find_map(|line| line.strip_prefix("quarantined "))
        .map(str::to_owned)
}

/// Issue #65: a source that hung once (an overloaded machine, say) is put aside, and the host
/// kokeWM starts by itself runs without it. The restart the user asks for tries it again,
/// unchanged, and once it passed its trial it is the last good one, put aside no more.
#[test]
#[ignore = "needs the C# launcher: scripts/check-cs.sh builds it and runs this test"]
fn a_restart_asked_for_brings_back_a_source_that_hung_once() {
    let flag = tempfile::tempdir().unwrap();
    let (places, mut harness) = Places::of_session(&source(
        "HangsOnce",
        &format!(
            "const string Flag = @\"{}\";\n\
             if (!File.Exists(Flag)) {{ File.WriteAllText(Flag, \"\"); Thread.Sleep(Timeout.Infinite); }}\n\
             return new PolicyBuilder().Bind(\"Mod+Shift+F11\", c => {{ }}).Build();",
            flag.path().join("hung").display()
        ),
        "",
    ));
    let first = harness.pid(POLICY).expect("started at once");
    next_host_serves(&mut harness, first);
    let hash = put_aside(&places).expect("the source is put aside");
    harness.pump_for(Duration::from_secs(2));
    assert!(
        places.markers().contains(&"running builtin".to_owned()),
        "the host kokeWM started by itself runs without it: {:?}",
        places.markers()
    );

    restart(&mut harness);
    assert_eq!(last_good_of(&mut harness, &places), hash);
    assert_eq!(put_aside(&places), None, "{:?}", places.markers());
    assert_eq!(harness.host.services().unwrap().failures(POLICY), 0);
}

/// Issue #65: a source that hangs again as the restart the user asked for tries it is put aside
/// again after that one try: the next host kokeWM starts by itself serves on without it.
#[test]
#[ignore = "needs the C# launcher: scripts/check-cs.sh builds it and runs this test"]
fn a_restart_asked_for_tries_a_source_that_hangs_once_only() {
    let out = tempfile::tempdir().unwrap();
    let tries = out.path().join("tries");
    let (places, mut harness) = Places::of_session(&source(
        "Hangs",
        &format!(
            "File.AppendAllText(@\"{}\", \"x\");\nThread.Sleep(Timeout.Infinite);\nreturn null!;",
            tries.display()
        ),
        "",
    ));
    let first = harness.pid(POLICY).expect("started at once");
    next_host_serves(&mut harness, first);
    let hash = put_aside(&places).expect("the source is put aside");

    let asked = restart(&mut harness);
    next_host_serves(&mut harness, asked);
    let next = harness.pid(POLICY);
    harness.pump_for(Duration::from_secs(3));
    assert_eq!(harness.pid(POLICY), next, "the next host serves on");
    assert_eq!(put_aside(&places), Some(hash));
    assert_eq!(std::fs::read_to_string(&tries).unwrap(), "xx");
    assert_eq!(harness.host.services().unwrap().failures(POLICY), 1);
}

/// A16: a session that ends (kokeWM exits, and its host with it) while a source is on trial
/// does not put the source aside: the run ended well, and the next start tries it again.
#[test]
#[ignore = "needs the C# launcher: scripts/check-cs.sh builds it and runs this test"]
fn a_session_that_ends_during_a_trial_does_not_put_the_source_aside() {
    let places = Places::of(&source(
        "Good",
        "return new PolicyBuilder().Bind(\"Mod+1\", c => c.Spawn(\"one\")).Build();",
        "",
    ));
    let mut harness = launcher(&places);
    let pid = harness.pid(POLICY).expect("started at once");
    harness.pump_within(PATIENCE, "the source never went on trial", |_| {
        places
            .markers()
            .iter()
            .any(|line| line.starts_with("pending "))
            && places
                .markers()
                .iter()
                .any(|line| line.starts_with("running ") && line != "running builtin")
    });
    drop(harness);
    assert!(wait_gone(pid), "the host ended with the session");
    let markers = places.markers();
    assert!(
        markers.iter().any(|line| line.starts_with("pending "))
            && !markers.iter().any(|line| line.starts_with("running ")),
        "the run ended well, with the source still pending: {markers:?}"
    );
}

/// H5: told its places as the runtime tells them (`app::policy_host`: the source in the
/// configuration directory's `policy/`, the state, the cache and the display's status file),
/// the host builds its source, then each save of it, swaps it in and says in its status file
/// what runs, and why a save that does not compile does not.
#[test]
#[ignore = "needs the C# launcher: scripts/check-cs.sh builds it and runs this test"]
fn a_saved_source_is_built_and_said_in_the_status() {
    let dll = std::env::var(LAUNCHER).expect("KOKE_TEST_POLICY_HOST names the launcher's dll");
    let root = tempfile::tempdir().unwrap();
    let dirs = Dirs {
        config: Some(root.path().join("config")),
        state: Some(root.path().join("state")),
        cache: Some(root.path().join("cache")),
        runtime: Some(root.path().join("runtime")),
        layout: InstallLayout::default(),
    };
    let config = PolicyConfig {
        host: Some(vec!["dotnet".into(), dll]),
        ..PolicyConfig::default()
    };
    let host = policy_host(&config, &dirs, OsStr::new("wayland-test"))
        .unwrap()
        .expect("a host");
    assert!(host.builds_source);
    let policy = root.path().join("config/policy");
    std::fs::create_dir_all(&policy).unwrap();
    let file = policy.join("Policy.cs");
    let binds = |key: &str| {
        source(
            "Mine",
            &format!("return new PolicyBuilder().Bind(\"{key}\", c => c.Spawn(\"x\")).Build();"),
            "",
        )
    };
    std::fs::write(&file, binds("Mod+1")).unwrap();
    let status_file = root
        .path()
        .join("runtime/kokewm-wayland-test/policy-status.json");
    let status = || std::fs::read_to_string(&status_file).unwrap_or_default();
    let vars = host
        .vars
        .clone()
        .into_iter()
        .chain([("DOTNET_EnableDiagnostics".into(), "0".into())]);
    let vars: Vec<(OsString, OsString)> = vars
        .chain(std::env::var_os("TMPDIR").map(|tmp| ("TMPDIR".into(), tmp)))
        .collect();
    let mut harness = Harness::with_vars(Mode::Wait, ClientCaps::NONE, vars);
    let link = ServiceLink::Channel { env: POLICY_FD_ENV };
    harness.add_program(POLICY, RestartMode::Eager, link, host.argv);

    harness.pump_within(PATIENCE, "the source never ran", |_| {
        status().contains("\"on_trial\": true")
    });
    let first = status();
    std::fs::write(&file, "BROKEN").unwrap();
    harness.pump_within(
        PATIENCE,
        "the save that does not compile was not said",
        |_| status().contains("does not compile"),
    );
    std::fs::write(&file, binds("Mod+2")).unwrap();
    harness.pump_within(PATIENCE, "the next save never ran", |_| {
        let now = status();
        now.contains("\"on_trial\": true") && now != first && !now.contains("does not compile")
    });
    assert!(harness.host.state.policy_answering());
    assert_eq!(harness.host.services().unwrap().failures(POLICY), 0);
}

/// m7-plan 4.3 (S2, J-5558; CX3-9): kokeWM bounds its launcher's managed heap
/// (`DOTNET_GCHeapHardLimit`, `policy_host::launcher_argv`; here 384 MiB, the product's 1 GiB
/// being past what a test should take). A good source (a binding) runs first, until it is the
/// last good one (its 10 s trial and an answered binding). Then the source is saved growing
/// (16 MiB at a time, up to 1.5 GiB) and the next session's host meets the bound: its
/// allocation fails inside the host (the source notes it in a file and throws on), which stops
/// alone (past its working-set limit it asks to be restarted), the growing source put aside,
/// while kokeWM's session carries on and the next host runs the last good one's copy, not the
/// built-in policy. The host never got near the 1.5 GiB.
#[test]
#[ignore = "needs the C# launcher: scripts/check-cs.sh builds it and runs this test"]
fn a_source_past_the_hosts_heap_bound_stops_the_host_alone() {
    const BOUND: u64 = 384 << 20;
    let places = Places::of(&source(
        "Good",
        "return new PolicyBuilder().Bind(\"Mod+Shift+F11\", c => { }).Build();",
        "",
    ));
    let dll = std::env::var(LAUNCHER).expect("KOKE_TEST_POLICY_HOST names the launcher's dll");
    let bounded = |places: &Places| {
        let mut harness = Harness::with_vars(Mode::Wait, ClientCaps::NONE, places.vars());
        let link = ServiceLink::Channel { env: POLICY_FD_ENV };
        harness.add_program(POLICY, RestartMode::Eager, link, launcher_argv(&dll, BOUND));
        harness
    };
    let mut harness = bounded(&places);
    let good = last_good_of(&mut harness, &places);
    let pid = harness.pid(POLICY).expect("the good source's host");
    drop(harness);
    assert!(wait_gone(pid), "the host ended with the session");

    let hit = places.path("heap-limit-hit");
    std::fs::write(
        places.path("policy").join("Policy.cs"),
        source(
            "Grows",
            &format!(
                "var held = new List<byte[]>();\n\
                 try {{ while (held.Count < 96) {{ var a = new byte[16 << 20]; Array.Fill(a, (byte)1); held.Add(a); }} }}\n\
                 catch (OutOfMemoryException) {{ File.WriteAllText(@\"{}\", \"heap-limit-hit\"); throw; }}\n\
                 throw new InvalidOperationException($\"grew to {{held.Count * 16}} MiB\");",
                hit.display()
            ),
            "",
        ),
    )
    .unwrap();
    let mut harness = bounded(&places);
    let first = harness.pid(POLICY).expect("started at once");
    let mut peak_kib = 0u64;
    let running_good = format!("running {good}");
    harness.pump_within(PATIENCE, "no next host ran the last good one", |h| {
        if let Some(kib) = high_water_kib(first) {
            peak_kib = peak_kib.max(kib);
        }
        h.pid(POLICY).is_some_and(|pid| pid != first)
            && h.host.state.policy_answering()
            && places.markers().contains(&running_good)
    });
    assert_eq!(
        std::fs::read_to_string(&hit).ok().as_deref(),
        Some("heap-limit-hit"),
        "the growing source met the heap's bound"
    );
    let markers = places.markers();
    assert!(
        markers.iter().any(|line| line.starts_with("quarantined "))
            && markers.contains(&format!("last-good {good}")),
        "the growing source is put aside and the good one stays the last good one: {markers:?}"
    );
    assert!(
        peak_kib > 0 && peak_kib < 1 << 20,
        "the bounded host peaked at {} MiB",
        peak_kib >> 10
    );
    harness.pump_for(Duration::from_secs(2));
    assert!(
        harness.host.state.policy_answering() && places.markers().contains(&running_good),
        "the next host serves on with the last good one"
    );
    assert!(harness.host.services().unwrap().failures(POLICY) <= 1);
}

/// Pumps until the source of `places` is the last good one (ADR-023: it ran its trial and
/// answered a request, here its first binding's, asked once a second); returns its hash.
fn last_good_of(harness: &mut Harness, places: &Places) -> String {
    harness.pump_within(PATIENCE, "the source never went on trial", |h| {
        h.host.state.policy_answering()
            && places
                .markers()
                .iter()
                .any(|line| line.starts_with("pending "))
    });
    for _ in 0..PATIENCE.as_secs() {
        if let Some(hash) = places
            .markers()
            .iter()
            .find_map(|line| line.strip_prefix("last-good "))
        {
            return hash.to_owned();
        }
        harness
            .host
            .state
            .run_policy_binding(crate::input::binding::PolicyBindingId(0));
        harness.pump_for(Duration::from_secs(1));
    }
    panic!(
        "the source never became the last good one: {:?}",
        places.markers()
    );
}

/// A process's peak resident memory (VmHWM), KiB, while it lives.
fn high_water_kib(pid: Pid) -> Option<u64> {
    std::fs::read_to_string(format!("/proc/{pid}/status"))
        .ok()?
        .lines()
        .find_map(|l| l.strip_prefix("VmHWM:"))?
        .trim()
        .trim_end_matches(" kB")
        .trim()
        .parse()
        .ok()
}

/// Whether process `pid` (reaped by the harness's drop) is gone.
fn wait_gone(pid: Pid) -> bool {
    !Path::new(&format!("/proc/{pid}")).exists()
}
