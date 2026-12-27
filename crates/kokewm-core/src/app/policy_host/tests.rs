// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: the policy process of a session, by `[policy]` and the session's directories.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use super::{PolicyHost, PolicyHostError, policy_host};
use crate::app::dirs::{Dirs, InstallLayout};
use crate::config::{self, PolicyConfig, PolicySource};

fn some(path: &str) -> Option<PathBuf> {
    Some(PathBuf::from(path))
}

/// An installed kokeWM's session, with every directory.
fn installed() -> Dirs {
    Dirs {
        config: some("/home/u/.config/kokewm"),
        state: some("/home/u/.local/state/kokewm"),
        cache: some("/home/u/.cache/kokewm"),
        runtime: some("/run/user/1000"),
        layout: InstallLayout::new(some("/usr/share/kokewm"), some("/usr/lib/kokewm")),
    }
}

/// A cargo build's session given `--config-dir` alone (the tests, the sessions of their own).
fn config_dir_alone() -> Dirs {
    Dirs {
        config: some("/s/config"),
        runtime: some("/run/user/1000"),
        ..Dirs::default()
    }
}

fn vars(pairs: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
    pairs
        .iter()
        .map(|(key, value)| (OsString::from(key), OsString::from(value)))
        .collect()
}

fn strings(argv: &[&str]) -> Vec<String> {
    argv.iter().map(|arg| (*arg).to_owned()).collect()
}

const DISPLAY: &str = "wayland-1";
const STATUS: (&str, &str) = (
    "KOKE_POLICY_STATUS",
    "/run/user/1000/kokewm-wayland-1/policy-status.json",
);
/// An installed kokeWM's policy host, its managed heap bounded to 1 GiB (J-5558).
const LAUNCHER: [&str; 5] = [
    "env",
    "DOTNET_EnableDiagnostics=0",
    "DOTNET_GCHeapHardLimit=0x40000000",
    "dotnet",
    "/usr/lib/kokewm/policy/Koke.Policy.Launcher.dll",
];

fn host(config: &PolicyConfig, dirs: &Dirs) -> Result<Option<PolicyHost>, PolicyHostError> {
    policy_host(config, dirs, OsStr::new(DISPLAY))
}

/// m3-plan 4.5: an installed kokeWM builds the source in `policy/` by default, with its own
/// launcher, which it tells every place (3.32) and the settings of the watch.
#[test]
fn an_installed_kokewm_builds_the_policy_source() {
    let expected = PolicyHost {
        argv: strings(&LAUNCHER),
        vars: vars(&[
            STATUS,
            ("KOKE_POLICY_SOURCE", "/home/u/.config/kokewm/policy"),
            ("KOKE_POLICY_STATE", "/home/u/.local/state/kokewm/policy"),
            ("KOKE_POLICY_CACHE", "/home/u/.cache/kokewm/policy"),
            ("KOKE_POLICY_WATCH", "1"),
            ("KOKE_POLICY_NOTIFY", "0"),
        ]),
        restart_vars: vars(&[("KOKE_POLICY_RETRY", "1")]),
        source: PolicySource::Directory,
        builds_source: true,
    };
    assert_eq!(
        host(&PolicyConfig::default(), &installed()),
        Ok(Some(expected.clone()))
    );
    let explicit = PolicyConfig {
        source: Some(PolicySource::Directory),
        ..PolicyConfig::default()
    };
    assert_eq!(host(&explicit, &installed()), Ok(Some(expected)));
}

#[test]
fn a_policy_path_changes_only_the_source_directory() {
    for (path, expected) in [
        ("/src/my policy", "/src/my policy"),
        ("profiles/work", "/home/u/.config/kokewm/profiles/work"),
        ("~/$HOME", "/home/u/.config/kokewm/~/$HOME"),
        (" mine ", "/home/u/.config/kokewm/ mine "),
    ] {
        let config = config::parse(&format!(
            "[policy]\npath = '{path}'\nwatch = false\nnotify = true"
        ))
        .unwrap();
        let host = host(&config.policy, &installed()).unwrap().unwrap();
        assert!(host.builds_source);
        assert_eq!(
            host.vars,
            vars(&[
                STATUS,
                ("KOKE_POLICY_SOURCE", expected),
                ("KOKE_POLICY_STATE", "/home/u/.local/state/kokewm/policy"),
                ("KOKE_POLICY_CACHE", "/home/u/.cache/kokewm/policy"),
                ("KOKE_POLICY_WATCH", "0"),
                ("KOKE_POLICY_NOTIFY", "1"),
            ])
        );
    }
}

#[test]
fn a_policy_path_does_not_enable_a_source_build() {
    for source in ["builtin", "none"] {
        let text = format!("[policy]\nsource = '{source}'");
        let original = config::parse(&text).unwrap();
        let custom = config::parse(&format!("{text}\npath = '/src'")).unwrap();
        assert_eq!(
            host(&custom.policy, &installed()),
            host(&original.policy, &installed())
        );
    }

    let config = config::parse("[policy]\npath = '/src'").unwrap();
    assert_eq!(host(&config.policy, &config_dir_alone()), Ok(None));
    for dirs in [
        Dirs {
            config: None,
            ..installed()
        },
        Dirs {
            state: None,
            ..installed()
        },
        Dirs {
            cache: None,
            ..installed()
        },
    ] {
        let host = host(&config.policy, &dirs).unwrap().unwrap();
        assert!(!host.builds_source);
        assert_eq!(host.vars, vars(&[STATUS]));
        assert_eq!(host.restart_vars, []);
    }
}

/// `watch = false` and `notify = true` reach the host.
#[test]
fn the_watch_and_the_notifications_are_told() {
    let config = PolicyConfig {
        watch: false,
        notify: true,
        ..PolicyConfig::default()
    };
    let host = host(&config, &installed()).unwrap().unwrap();
    let told: Vec<_> = host
        .vars
        .iter()
        .filter(|(key, _)| key == "KOKE_POLICY_WATCH" || key == "KOKE_POLICY_NOTIFY")
        .cloned()
        .collect();
    assert_eq!(
        told,
        vars(&[("KOKE_POLICY_WATCH", "0"), ("KOKE_POLICY_NOTIFY", "1")])
    );
}

/// A cargo build runs no policy process unless `[policy] host` names one (FloatingPolicy
/// decides): its default is `none` (A12).
#[test]
fn a_cargo_build_runs_no_policy_process_by_default() {
    assert_eq!(
        host(&PolicyConfig::default(), &config_dir_alone()),
        Ok(None)
    );
}

/// `[policy] host` alone (M2's configurations, the e2e) runs that process; without a state
/// and a cache directory (`--config-dir` alone) it is told no source to build, so that it
/// writes nothing of the user's: it runs the built-in policy. It is told the status file.
#[test]
fn a_host_without_state_or_cache_builds_no_source() {
    let config = PolicyConfig {
        host: Some(strings(&["dotnet", "Koke.Policy.Launcher.dll"])),
        ..PolicyConfig::default()
    };
    assert_eq!(
        host(&config, &config_dir_alone()),
        Ok(Some(PolicyHost {
            argv: strings(&["dotnet", "Koke.Policy.Launcher.dll"]),
            vars: vars(&[STATUS]),
            restart_vars: Vec::new(),
            source: PolicySource::Directory,
            builds_source: false,
        }))
    );
}

/// `[policy] host` replaces the launcher only: it is told the same places (3.32).
#[test]
fn a_host_of_ones_own_is_told_the_same_places() {
    let config = PolicyConfig {
        host: Some(strings(&["dotnet", "/src/Koke.Policy.Launcher.dll"])),
        ..PolicyConfig::default()
    };
    let host = host(&config, &installed()).unwrap().unwrap();
    assert_eq!(
        host.argv,
        strings(&["dotnet", "/src/Koke.Policy.Launcher.dll"])
    );
    assert!(host.builds_source);
    assert_eq!(host.vars.len(), 6);
}

/// `builtin` runs the host with its built-in policy: no source, state or cache; `none` runs no
/// policy process, even with a `host`.
#[test]
fn builtin_builds_nothing_and_none_runs_nothing() {
    let builtin = PolicyConfig {
        source: Some(PolicySource::Builtin),
        ..PolicyConfig::default()
    };
    assert_eq!(
        host(&builtin, &installed()),
        Ok(Some(PolicyHost {
            argv: strings(&LAUNCHER),
            vars: vars(&[STATUS]),
            restart_vars: Vec::new(),
            source: PolicySource::Builtin,
            builds_source: false,
        }))
    );
    let none = PolicyConfig {
        source: Some(PolicySource::Off),
        host: Some(strings(&["koke-policy"])),
        ..PolicyConfig::default()
    };
    assert_eq!(host(&none, &installed()), Ok(None));
}

/// A policy source or the built-in one asked of a cargo build without `host` has no process
/// to run it: said.
#[test]
fn a_policy_without_a_process_to_run_it_is_refused() {
    for (source, word) in [
        (PolicySource::Directory, "policy"),
        (PolicySource::Builtin, "builtin"),
    ] {
        let config = PolicyConfig {
            source: Some(source),
            ..PolicyConfig::default()
        };
        assert_eq!(
            host(&config, &config_dir_alone()),
            Err(PolicyHostError::NoHost(word))
        );
    }
}

/// The status file is the display's (its socket's name, given as a name or a path, A12), in
/// the runtime directory; without one there is none.
#[test]
fn the_status_file_is_the_displays() {
    let config = PolicyConfig {
        source: Some(PolicySource::Builtin),
        ..PolicyConfig::default()
    };
    let at = |display: &str| {
        policy_host(&config, &installed(), OsStr::new(display))
            .unwrap()
            .unwrap()
            .vars
    };
    assert_eq!(
        at("/run/user/1000/kokewm-3"),
        vars(&[(
            "KOKE_POLICY_STATUS",
            "/run/user/1000/kokewm-kokewm-3/policy-status.json"
        )])
    );
    let no_runtime = Dirs {
        runtime: None,
        ..installed()
    };
    let host = policy_host(&config, &no_runtime, OsStr::new(DISPLAY))
        .unwrap()
        .unwrap();
    assert!(host.vars.is_empty(), "{:?}", host.vars);
}
