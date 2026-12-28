// SPDX-License-Identifier: GPL-3.0-or-later
//! The policy process a session runs (m3-plan 3.32, 4.5, H5), from `[policy]` and the
//! session's directories: what it is (an installed kokeWM's launcher, or `[policy] host`) and
//! what kokeWM tells it in its environment. The host looks for no place itself (3.32): the
//! source at `[policy] path` (default `policy/` under the configuration directory), its markers
//! and compile cache in the state and cache directories, and its status file in the display's
//! runtime directory (`kokewm-<display>/`, so that a nested session or a second one does not
//! write over another's, A12). Without a configuration, state or cache directory (for example,
//! with `--config-dir` alone), the host gets no source and runs its built-in policy.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use super::dirs::Dirs;
use crate::config::{PolicyConfig, PolicySource};

/// The skel's module of the default policy's source, and its directory in the configuration
/// directory.
pub(crate) const SOURCE_DIR: &str = "policy";
/// The directory of the policy's markers in the state directory, and of its compile cache in
/// the cache directory.
const HOST_DIR: &str = "policy";
/// An installed kokeWM's policy host, in its library directory.
const LAUNCHER: &str = "policy/Koke.Policy.Launcher.dll";
/// The status file, in the display's runtime directory.
const STATUS_FILE: &str = "policy-status.json";
/// The bound of an installed kokeWM's policy host's managed heap (m7-plan 4.3, J-5558): .NET's
/// `DOTNET_GCHeapHardLimit` (RLIMIT_AS cannot bound .NET, whose GC reserves address space up
/// front). At least 3 times the peak of the correct compiles measured in S2 (the default
/// package's and a large user policy's, `docs/research/evidence/m7-s2/`); past it the host's
/// allocations fail and it stops alone, and the supervisor's rules go on as for any end.
pub(crate) const GC_HEAP_LIMIT: u64 = 1 << 30;

/// The variables kokeWM tells the host (3.32; the launcher reads them).
const SOURCE_ENV: &str = "KOKE_POLICY_SOURCE";
const STATE_ENV: &str = "KOKE_POLICY_STATE";
const CACHE_ENV: &str = "KOKE_POLICY_CACHE";
const STATUS_ENV: &str = "KOKE_POLICY_STATUS";
const WATCH_ENV: &str = "KOKE_POLICY_WATCH";
const NOTIFY_ENV: &str = "KOKE_POLICY_NOTIFY";
const RETRY_ENV: &str = "KOKE_POLICY_RETRY";

/// The policy process of a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PolicyHost {
    /// The process to start.
    pub(crate) argv: Vec<String>,
    /// What it is told, over the services' environment.
    pub(crate) vars: Vec<(OsString, OsString)>,
    /// What it is told besides when the user restarted it (`kokectl policy restart`): to try a
    /// source put aside after it failed again.
    pub(crate) restart_vars: Vec<(OsString, OsString)>,
    /// The policy it runs (`[policy] source`, or the build's when it is not set).
    pub(crate) source: PolicySource,
    /// Whether the host builds the session's policy source.
    pub(crate) builds_source: bool,
}

/// Why the session runs no policy process although its `[policy]` asks for one.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(crate) enum PolicyHostError {
    /// Neither an installed kokeWM's library directory nor `[policy] host` names a process.
    #[error(
        "[policy] source = \"{0}\" needs a policy process: an installed kokeWM's (its library \
         directory, --lib-dir) or [policy] host"
    )]
    NoHost(&'static str),
    /// The library directory cannot be put in the host's arguments.
    #[error("the library directory {0:?} is no UTF-8 path")]
    LibNotUtf8(PathBuf),
}

/// The policy process of the session of the Wayland display `display` (its socket's name, or a
/// path to it) with `config` in `dirs`. `[policy] source` unset is `"policy"` for an installed
/// kokeWM (it has a library directory) or with `[policy] host` (M2's configurations), and
/// `"none"` otherwise (a cargo build: A12). `"none"` runs no policy process: `Ok(None)`.
pub(crate) fn policy_host(
    config: &PolicyConfig,
    dirs: &Dirs,
    display: &OsStr,
) -> Result<Option<PolicyHost>, PolicyHostError> {
    let source = config
        .source
        .unwrap_or(if config.host.is_some() || dirs.layout.lib.is_some() {
            PolicySource::Directory
        } else {
            PolicySource::Off
        });
    let word = match source {
        PolicySource::Off => return Ok(None),
        PolicySource::Directory => "policy",
        PolicySource::Builtin => "builtin",
    };
    let argv = match (&config.host, &dirs.layout.lib) {
        (Some(host), _) => host.clone(),
        (None, Some(lib)) => launcher(lib)?,
        (None, None) => return Err(PolicyHostError::NoHost(word)),
    };
    let mut vars = Vec::new();
    if let Some(status) = status_file(dirs.runtime.as_deref(), display) {
        vars.push((STATUS_ENV.into(), status.into_os_string()));
    }
    let places = match (source, &dirs.config, &dirs.state, &dirs.cache) {
        (PolicySource::Directory, Some(config_dir), Some(state), Some(cache)) => Some([
            (
                SOURCE_ENV,
                config_dir.join(config.path.as_deref().unwrap_or(SOURCE_DIR)),
            ),
            (STATE_ENV, state.join(HOST_DIR)),
            (CACHE_ENV, cache.join(HOST_DIR)),
        ]),
        _ => None,
    };
    let builds_source = places.is_some();
    for (key, place) in places.into_iter().flatten() {
        vars.push((key.into(), place.into_os_string()));
    }
    let mut restart_vars = Vec::new();
    if builds_source {
        vars.push((WATCH_ENV.into(), flag(config.watch)));
        vars.push((NOTIFY_ENV.into(), flag(config.notify)));
        restart_vars.push((RETRY_ENV.into(), flag(true)));
    }
    Ok(Some(PolicyHost {
        argv,
        vars,
        restart_vars,
        source,
        builds_source,
    }))
}

/// An installed kokeWM's launcher in its library directory `lib`, bounded by
/// [`GC_HEAP_LIMIT`].
fn launcher(lib: &Path) -> Result<Vec<String>, PolicyHostError> {
    let dll = lib.join(LAUNCHER);
    let dll = dll
        .to_str()
        .ok_or_else(|| PolicyHostError::LibNotUtf8(lib.to_owned()))?;
    Ok(launcher_argv(dll, GC_HEAP_LIMIT))
}

/// The arguments that run the launcher `dll` with its managed heap bounded to `gc_heap_limit`
/// bytes and .NET's diagnostics off (they would make a socket in the temporary directory; the
/// services' environment passes no `DOTNET_*`, so both go in the arguments).
pub(crate) fn launcher_argv(dll: &str, gc_heap_limit: u64) -> Vec<String> {
    vec![
        "env".into(),
        "DOTNET_EnableDiagnostics=0".into(),
        format!("DOTNET_GCHeapHardLimit={gc_heap_limit:#x}"),
        "dotnet".into(),
        dll.into(),
    ]
}

/// `<runtime>/kokewm-<display>/policy-status.json`, where `display` is the socket's name or a
/// path to it; none without a runtime directory or a display's name.
fn status_file(runtime: Option<&Path>, display: &OsStr) -> Option<PathBuf> {
    let name = Path::new(display).file_name()?;
    let mut dir = OsString::from("kokewm-");
    dir.push(name);
    Some(runtime?.join(dir).join(STATUS_FILE))
}

fn flag(on: bool) -> OsString {
    OsString::from(if on { "1" } else { "0" })
}

#[cfg(test)]
mod tests;
