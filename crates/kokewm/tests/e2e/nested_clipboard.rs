// SPDX-License-Identifier: GPL-3.0-or-later
//! The clipboard manager (M2 acceptance 4, row D2): in the nested kokewm, cliphist
//! (`wl-paste --watch cliphist store`, over data control) records what wl-copy copies; once
//! wl-copy ends, nothing is copied any more; what cliphist kept goes back with wl-copy, and
//! wl-paste pastes it. All of it runs in the session's sandbox, its database in the test's
//! artifacts.

use std::fs;
use std::path::Path;
use std::time::Duration;

use crate::artifacts::Artifacts;
use crate::nested_session::{Host, NestedSession};
use crate::sway::HostRenderer;

/// The programs the test runs, and their packages.
const PROGRAMS: [(&str, &str); 3] = [
    ("wl-copy", "wl-clipboard"),
    ("wl-paste", "wl-clipboard"),
    ("cliphist", "cliphist"),
];
/// What is copied.
const TEXT: &str = "kokeWM clipboard e2e";
/// How long the script may take: each of its waits gives up after 20 s.
const RUN_TIMEOUT: Duration = Duration::from_secs(90);
/// The marks the script writes into `steps.log`, in order.
const STEPS: [&str; 4] = ["stored", "empty after exit", "restored", "pasted"];

/// The script `--run` starts in kokewm: every wait polls with a bound, and every process it
/// starts in the background it stops by the pid it recorded.
fn script(dir: &Path) -> String {
    let dir = dir.display();
    format!(
        r#"set -u
dir='{dir}'
db="$dir/cliphist.db"
text='{TEXT}'
step() {{ echo "$1" >>"$dir/steps.log"; }}
fail() {{ echo "failed: $1" >>"$dir/steps.log"; kill $pids 2>/dev/null; exit 1; }}
waits() {{ n=0; until "$@"; do n=$((n + 1)); [ "$n" -lt 400 ] || return 1; sleep 0.05; done; }}
stored() {{ cliphist -db-path "$db" list 2>/dev/null | grep -q "$text"; }}
empty() {{ ! wl-paste --no-newline >/dev/null 2>&1; }}
pastes() {{ [ "$(wl-paste --no-newline 2>/dev/null)" = "$text" ]; }}

wl-paste --watch cliphist -db-path "$db" store >>"$dir/watch.log" 2>&1 &
watch=$!
printf '%s' "$text" | wl-copy --foreground >>"$dir/copy.log" 2>&1 &
copy=$!
pids="$watch $copy"
waits stored || fail "cliphist did not store the copy"
step stored
kill "$copy"
wait "$copy"
pids=$watch
waits empty || fail "the selection outlived wl-copy"
step "empty after exit"
cliphist -db-path "$db" list | head -n 1 | cliphist -db-path "$db" decode >"$dir/restored" \
  || fail "cliphist did not decode"
wl-copy --foreground <"$dir/restored" >>"$dir/copy.log" 2>&1 &
pids="$pids $!"
waits pastes || fail "wl-paste did not paste what cliphist gave back"
step restored
wl-paste --no-newline >"$dir/pasted" || fail "wl-paste failed"
step pasted
kill $pids
wait
"#
    )
}

#[test]
fn nested_clipboard_cliphist_gives_back_what_an_ended_client_copied() {
    assert_installed();
    let artifacts =
        Artifacts::new("nested_clipboard_cliphist_gives_back_what_an_ended_client_copied");
    let script_path = artifacts.path("clipboard.sh");
    artifacts.write("clipboard.sh", script(artifacts.dir()));
    let command = format!(
        "sh '{}' >>'{}' 2>&1",
        script_path.display(),
        artifacts.path("script.log").display()
    );
    let mut s = NestedSession::start(
        artifacts,
        Host::full_hd(HostRenderer::Gles2, 1.0),
        &["--run", &command, "--exit-when-clients-exit"],
    );

    s.expect_exit(0, RUN_TIMEOUT);

    let steps = fs::read_to_string(s.artifacts.path("steps.log")).unwrap_or_default();
    assert_eq!(
        steps.lines().collect::<Vec<_>>(),
        STEPS,
        "see {}",
        s.artifacts.dir().display()
    );
    let pasted = fs::read_to_string(s.artifacts.path("pasted")).expect("the paste");
    assert_eq!(pasted, TEXT);
}

fn assert_installed() {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let missing: Vec<String> = PROGRAMS
        .iter()
        .filter(|(program, _)| {
            !std::env::split_paths(&path).any(|dir| is_executable(&dir.join(program)))
        })
        .map(|(program, package)| format!("{program} (package {package})"))
        .collect();
    assert!(
        missing.is_empty(),
        "install the clipboard programs: {}",
        missing.join(", ")
    );
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}
