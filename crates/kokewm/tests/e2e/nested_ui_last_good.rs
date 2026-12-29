// SPDX-License-Identifier: GPL-3.0-or-later
//! The last good copy of the policy's UI across kokeWM's restart (m6-plan U10, 6.1's
//! `nested_ui_last_good_restart`, 付録 C の C-48; judgment-log 77.7's J-4429), with F1's glass
//! combination "kokeWM ends while it writes the copy" (m6-plan F1's note of 2026-10-23).
//!
//! The first session runs the UI sample (`policy/samples/ui-decoration`) as a user's
//! `[policy] source` with a state directory: its decorations decorate a window of the sample's
//! rebuilt title bar (app id `kokewm-ui-sample`, insets 24 above and 2 around) and kokeWM writes
//! their copy (`<state>/ui/last-good.bin`). A save then gives that title bar 30 above, and
//! kokewm is ended (SIGTERM) as soon as the copy's temporary file shows (the write of the new
//! declarations), or the copy changes, or three seconds later. The second session, of the same
//! state directory and no policy host at all, reads a whole copy (no WARN that it is not used),
//! removes the dead process's temporary file (the one the end left, or one planted when the
//! end removed its own: `end.txt` says which), and decorates a window of the sample's app id with
//! the copy's title bar (24 or 30 above as the end fell; 30 when the copy changed before it) and
//! any other window with the sample's other decoration, not kokeWM's emergency frame. Its
//! expectation follows where the end fell (I3-2): after the copy changed, or while a temporary
//! file was there (a graceful end finishes the write it is in), the saved title bar; before
//! either, either one. A write stopped between its temporary file and its rename (a crash) is
//! the L2 `app::ui::last_good::tests::a_write_stopped_before_its_rename_leaves_the_copy_before_it`.

use std::fs;
use std::time::{Duration, SystemTime};

use koke_ipc::reply::UiInsets;
use nix::sys::signal::Signal;

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::kokewm::Launch;
use crate::nested_policy::{FLAGGED_APP, UI_CHANGED, UI_DRIVE_LOG};
use crate::nested_session::{EXIT_TIMEOUT, Host, NestedSession};
use crate::policy_source::{self, Source, repository_file};
use crate::shell_glass::{REBUILT, SceneWindow};
use crate::shell_ipc::Ipc;
use crate::sway::{HostRenderer, STILL_ANIMATIONS};

/// The UI sample, from the repository's root.
const SAMPLE: &str = "policy/samples/ui-decoration/UiDecoration.cs";
/// The sample's rebuilt title bar's insets, as the sample has them and as the save makes them.
const SAMPLE_INSETS: &str = "new(top: 24, right: 2, bottom: 2, left: 2)";
const SAVED_INSETS: &str = "new(top: 30, right: 2, bottom: 2, left: 2)";
const SAVED: UiInsets = UiInsets { top: 30, ..REBUILT };
/// The copy and its directory in the state directory.
const COPY_DIR: &str = "ui";
const COPY: &str = "last-good.bin";
/// What kokewm warns of a copy it does not use.
const UNUSED: [&str; 3] = [
    "kokeWM cannot read its copy of the policy's UI",
    "kokeWM's copy of the policy's UI is not used",
    "kokeWM does not use stages of its copy of the policy's UI",
];
/// How long kokewm may take to write the copy, and the longest the end waits for its write.
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);
const END_WAIT: Duration = Duration::from_secs(3);
const POLL: Duration = Duration::from_millis(20);
const FAST_POLL: Duration = Duration::from_millis(1);

/// When the first session ended, in the copy's write.
#[derive(Debug, PartialEq, Eq)]
enum EndFell {
    /// While a temporary file of the copy was there.
    WhileWritten,
    /// After the copy changed.
    AfterTheWrite,
    /// Before either was seen.
    Before,
}

#[test]
fn nested_ui_last_good_restart() {
    let artifacts = Artifacts::new("nested_ui_last_good_restart");
    let sample = repository_file(SAMPLE);
    let source = Source {
        files: &[("UiDecoration.cs", &sample)],
        state: None,
        cache: None,
        animations: STILL_ANIMATIONS,
        args: &[],
    };
    let (mut p, state) = policy_source::start(artifacts, &source);
    let ipc = Ipc::of(p.s.sway.runtime_dir(), &p.s.kokewm);
    let window = SceneWindow::map(&p.s.kokewm, FLAGGED_APP, "plain");
    window.until_shown(&ipc, "the sample's title bar", |w| {
        w.shows == "decorated" && w.insets == REBUILT
    });
    let dir = state.join(COPY_DIR);
    let copy = dir.join(COPY);
    // The default package's declarations are written first, the sample's a second after they
    // came: a save before that write would take it for its own.
    let written = poll(WRITE_TIMEOUT, POLL, || {
        names(&copy, FLAGGED_APP).then(|| modified(&copy)).flatten()
    });
    let written = written.unwrap_or_else(|| panic!("no copy of the sample at {}", copy.display()));

    let declared = p.count(|l| l.contains(UI_CHANGED));
    let policy = p.s.artifacts.path("config/policy/UiDecoration.cs");
    let text = fs::read_to_string(&policy).expect("the copy of the sample");
    assert!(
        text.contains(SAMPLE_INSETS),
        "the sample's title bar is as this test saves it"
    );
    fs::write(&policy, text.replace(SAMPLE_INSETS, SAVED_INSETS)).expect("the save");
    p.wait_for("the saved declarations", declared + 1, |l| {
        l.contains(UI_CHANGED)
    });
    let fell = poll(END_WAIT, FAST_POLL, || {
        if temporary_files(&dir) > 0 {
            Some(EndFell::WhileWritten)
        } else if modified(&copy).is_some_and(|m| m != written) {
            Some(EndFell::AfterTheWrite)
        } else {
            None
        }
    })
    .unwrap_or(EndFell::Before);
    let dead = p.s.kokewm.pid();
    p.s.kokewm.signal(Signal::SIGTERM);
    p.s.expect_exit(0, EXIT_TIMEOUT);
    // A graceful end may remove its own temporary file: if none survived, one of the dead
    // process is planted, so that the second session's removal is seen either way.
    let survived = temporary_files(&dir);
    if survived == 0 {
        fs::write(dir.join(format!(".{COPY}.{dead}.tmp")), b"half").expect("a planted file");
    }
    assert_eq!(
        temporary_files(&dir),
        survived.max(1),
        "a temporary file to remove"
    );
    p.s.artifacts.write(
        "end.txt",
        format!("the end fell {fell:?}; {survived} temporary files survived it\n"),
    );
    drop(window);
    drop(p);

    let next = Artifacts::new("nested_ui_last_good_restart.next");
    let config = next.path("config");
    fs::create_dir_all(&config).expect("kokewm's configuration directory");
    fs::write(
        config.join("config.toml"),
        format!("[ime]\nenabled = false\n\n[xwayland]\nenabled = false\n{STILL_ANIMATIONS}"),
    )
    .expect("kokewm's configuration");
    let [config, state_arg, cache] = [config, state.clone(), next.path("cache")]
        .map(|dir| dir.to_str().expect("a UTF-8 path").to_owned());
    let args = [
        "--config-dir",
        &config,
        "--state-dir",
        &state_arg,
        "--cache-dir",
        &cache,
    ];
    let launch = Launch {
        log: Some(UI_DRIVE_LOG),
        ..Launch::default()
    };
    let mut s =
        NestedSession::start_with(next, Host::full_hd(HostRenderer::Gles2, 1.0), &args, launch);
    let log = s.kokewm.log();
    let unused: Vec<&str> = log
        .lines()
        .filter(|l| UNUSED.iter().any(|w| l.contains(w)))
        .collect();
    assert!(unused.is_empty(), "the copy is not whole: {unused:#?}");
    assert_eq!(
        temporary_files(&dir),
        0,
        "the dead process's temporary file is gone"
    );

    let ipc = Ipc::of(s.sway.runtime_dir(), &s.kokewm);
    let flagged = SceneWindow::map(&s.kokewm, FLAGGED_APP, "plain");
    let shown = flagged.until_shown(&ipc, "the copy's title bar", |w| {
        w.shows == "decorated" && (w.insets == REBUILT || w.insets == SAVED)
    });
    match fell {
        EndFell::AfterTheWrite => {
            assert_eq!(shown.insets, SAVED, "the copy written before the end")
        }
        // A SIGTERM ends kokewm gracefully: the copy's writer finishes the write it is in
        // before kokewm exits (its thread is joined), so the copy is the saved one.
        EndFell::WhileWritten => {
            assert_eq!(shown.insets, SAVED, "the write the end fell in, finished");
            assert_eq!(survived, 0, "the finished write left no temporary file");
        }
        // The save's write may have been due yet or not.
        EndFell::Before => {}
    }
    let other = SceneWindow::map(&s.kokewm, "plain", "plain");
    other.until_shown(&ipc, "the copy's other decoration", |w| {
        w.shows == "decorated"
    });
    drop(flagged);
    drop(other);
    s.close_from_host();
}

/// Whether the copy at `path` has a declaration that names the app id `app`.
fn names(path: &std::path::Path, app: &str) -> bool {
    fs::read(path).is_ok_and(|copy| copy.windows(app.len()).any(|w| w == app.as_bytes()))
}

/// When `path` was last modified, if it is there.
fn modified(path: &std::path::Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// How many temporary files of the copy `dir` holds (`.last-good.bin.<pid>.tmp`).
fn temporary_files(dir: &std::path::Path) -> usize {
    let prefix = format!(".{COPY}.");
    fs::read_dir(dir).map_or(0, |entries| {
        entries
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_str()
                    .is_some_and(|n| n.starts_with(&prefix) && n.ends_with(".tmp"))
            })
            .count()
    })
}
