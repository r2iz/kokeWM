// SPDX-License-Identifier: GPL-3.0-or-later
//! The trial markers in a temporary state directory (m4-plan G8's L1): what is written,
//! when a trial is proven or fails, what a start makes of what was left, and when the heavy
//! effects stay off. No test reads or writes the user's state directory.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::time::Duration;

use koke_resource::retire::GpuPoint;
use koke_time::MonoTime;
use tempfile::TempDir;

use super::dir::FsOp;
use super::{
    Admission, BuildId, BuiltinEffect, ExeStamp, Markers, MarkersOff, PROVEN_AFTER, TrialKey,
    TrialPlace, TrialState, Trials,
};

/// Effects as the markers know them.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Fx {
    Zap,
    Expo,
    Cube,
}

impl BuiltinEffect for Fx {
    const ALL: &'static [Self] = &[Self::Zap, Self::Expo, Self::Cube];

    fn name(self) -> &'static str {
        match self {
            Self::Zap => "zap",
            Self::Expo => "expo",
            Self::Cube => "cube",
        }
    }
}

const BUILD: &str = "a1b2c3d4e5f6-000000000000-111111111111";
const OTHER_BUILD: &str = "ffffffffffff-000000000000-111111111111";

fn build(id: &str) -> Option<BuildId> {
    BuildId::of(id, || Err(std::io::ErrorKind::NotFound.into()))
}

fn at(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(ms))
}

fn after(t: MonoTime, d: Duration) -> MonoTime {
    t.checked_add(d).unwrap()
}

fn open_in(state: &Path, id: &str) -> Trials<Fx> {
    Trials::open(TrialPlace {
        state: Some(state),
        bypass: false,
        build: build(id),
    })
}

/// How many times [`reopen_in`] tries, a millisecond apart (at least 10 s): far longer than a
/// child takes from its fork to its exec, even on a loaded machine.
const REOPEN_TRIES: usize = 10_000;

/// Opens the markers in `state` again, after an earlier `Trials` there was dropped: while a
/// child another test forked still holds the lock (its copy of the descriptor, until it
/// execs: `a_next_session_waits_out_a_forked_childs_copy_of_the_lock`), the directory is
/// tried again, up to [`REOPEN_TRIES`] times.
fn reopen_in(state: &Path, id: &str) -> Trials<Fx> {
    for _ in 1..REOPEN_TRIES {
        let trials = open_in(state, id);
        if trials.markers() != Markers::Off(MarkersOff::Held) {
            return trials;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    open_in(state, id)
}

fn trial_dir(state: &TempDir) -> std::path::PathBuf {
    state.path().join("trial")
}

fn files(state: &TempDir) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(trial_dir(state))
        .map(|dir| {
            dir.map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

fn read(state: &TempDir, name: &str) -> String {
    fs::read_to_string(trial_dir(state).join(name)).unwrap_or_default()
}

/// The durable replacement of `name`.
fn durable_write(name: &str) -> [FsOp; 4] {
    [
        FsOp::Write(name.into()),
        FsOp::SyncFile(name.into()),
        FsOp::Rename(name.into()),
        FsOp::SyncDir,
    ]
}

/// Uses `effect` in submission `point` from `t`: the submission completes and shows at `t`.
fn use_and_show(trials: &mut Trials<Fx>, effect: Fx, point: u64, t: MonoTime) {
    assert_eq!(trials.admit(effect, t), Admission::Allowed);
    trials.used(effect, GpuPoint::new(point));
    trials.completed(GpuPoint::new(point), t);
    trials.presented(GpuPoint::new(point), t);
}

/// The first use writes the marker durably (a temporary file, synced, renamed, the
/// directory synced), with the build, the effect, the trial's generation and the pid; a
/// second use writes nothing.
#[test]
fn a_first_use_writes_the_marker_durably() {
    let state = tempfile::tempdir().unwrap();
    let mut trials = open_in(state.path(), BUILD);
    assert_eq!(trials.markers(), Markers::On);
    trials.take_ops();
    assert_eq!(trials.admit(Fx::Zap, at(0)), Admission::Allowed);
    assert_eq!(trials.take_ops(), durable_write("zap"));
    assert_eq!(trials.state_of(Fx::Zap), TrialState::Trying);
    let marker = read(&state, "zap");
    let lines: Vec<&str> = marker.lines().collect();
    assert_eq!(
        lines[..4],
        [
            "kokewm trial marker 1",
            &format!("build={BUILD}"),
            "effect=zap",
            "generation=1",
        ]
    );
    assert_eq!(lines[4], format!("pid={}", std::process::id()));
    assert!(lines[5].starts_with("started="), "{marker}");

    assert_eq!(trials.admit(Fx::Zap, at(0)), Admission::Allowed);
    assert_eq!(trials.take_ops(), []);
    assert_eq!(trials.admit(Fx::Expo, at(0)), Admission::Allowed);
    assert!(read(&state, "expo").contains("generation=2"));
}

/// Showing a frame is not enough: the submission that used the effect must have completed
/// on the GPU; then, ten seconds without a loss prove it. The proof is written durably
/// before the marker goes.
#[test]
fn a_trial_is_proven_by_its_completed_and_shown_use_and_ten_quiet_seconds() {
    let state = tempfile::tempdir().unwrap();
    let mut trials = open_in(state.path(), BUILD);
    let t0 = at(1_000);
    assert_eq!(trials.admit(Fx::Zap, at(0)), Admission::Allowed);
    trials.used(Fx::Zap, GpuPoint::new(5));
    trials.presented(GpuPoint::new(5), t0);
    trials.completed(GpuPoint::new(4), t0);
    trials.tick(after(t0, Duration::from_secs(60)));
    assert_eq!(trials.state_of(Fx::Zap), TrialState::Trying);
    assert_eq!(trials.deadline(), None);

    let t1 = after(t0, Duration::from_secs(61));
    trials.completed(GpuPoint::new(5), t1);
    assert_eq!(trials.deadline(), Some(after(t1, PROVEN_AFTER)));
    trials.take_ops();
    trials.tick(after(t1, PROVEN_AFTER - Duration::from_millis(1)));
    assert_eq!(trials.state_of(Fx::Zap), TrialState::Trying);
    assert_eq!(trials.take_ops(), []);
    trials.tick(after(t1, PROVEN_AFTER));
    assert_eq!(trials.state_of(Fx::Zap), TrialState::Proven);
    let mut proved = durable_write("proven").to_vec();
    proved.extend([FsOp::Remove("zap".into()), FsOp::SyncDir]);
    assert_eq!(trials.take_ops(), proved);
    assert_eq!(files(&state), ["proven"]);
    assert_eq!(
        read(&state, "proven"),
        format!("kokewm trial proven 1\nzap {BUILD}\n")
    );
    assert_eq!(trials.deadline(), None);
}

/// A frame shown before the effect's use does not count; one of a later submission does.
#[test]
fn only_a_frame_of_the_use_or_later_counts() {
    let state = tempfile::tempdir().unwrap();
    let mut trials = open_in(state.path(), BUILD);
    let t0 = at(0);
    trials.admit(Fx::Zap, at(0));
    trials.used(Fx::Zap, GpuPoint::new(10));
    trials.completed(GpuPoint::new(12), t0);
    trials.presented(GpuPoint::new(9), t0);
    assert_eq!(trials.deadline(), None);
    let t1 = at(500);
    trials.presented(GpuPoint::new(11), t1);
    assert_eq!(trials.deadline(), Some(after(t1, PROVEN_AFTER)));
}

/// A proven effect stays proven in the next session: it is used without a marker.
#[test]
fn a_proof_survives_the_session() {
    let state = tempfile::tempdir().unwrap();
    let mut trials = open_in(state.path(), BUILD);
    use_and_show(&mut trials, Fx::Zap, 1, at(0));
    trials.tick(after(at(0), PROVEN_AFTER));
    drop(trials);

    let mut next = reopen_in(state.path(), BUILD);
    assert_eq!(next.state_of(Fx::Zap), TrialState::Proven);
    next.take_ops();
    assert_eq!(next.admit(Fx::Zap, at(0)), Admission::Allowed);
    assert_eq!(next.take_ops(), []);
}

/// A loss during a trial fails it, at once and for every effect on trial (one cannot tell
/// which brought the device down): they are quarantined and their markers go. A trial whose
/// proof came before the loss stays proven.
#[test]
fn a_loss_during_a_trial_quarantines_its_effects_at_once() {
    let state = tempfile::tempdir().unwrap();
    let mut trials = open_in(state.path(), BUILD);
    use_and_show(&mut trials, Fx::Cube, 1, at(0));
    trials.tick(after(at(0), PROVEN_AFTER));
    use_and_show(&mut trials, Fx::Zap, 2, at(20_000));
    trials.admit(Fx::Expo, at(0));
    trials.tick(after(at(20_000), PROVEN_AFTER - Duration::from_millis(1)));
    trials.device_lost();
    assert_eq!(trials.state_of(Fx::Zap), TrialState::Quarantined);
    assert_eq!(trials.state_of(Fx::Expo), TrialState::Quarantined);
    assert_eq!(trials.state_of(Fx::Cube), TrialState::Proven);
    assert_eq!(trials.deadline(), None);
    assert_eq!(files(&state), ["proven", "quarantined"]);
    assert_eq!(
        read(&state, "quarantined"),
        format!("kokewm trial quarantined 1\nzap {BUILD}\nexpo {BUILD}\n")
    );
    assert_eq!(trials.admit(Fx::Zap, at(0)), Admission::Quarantined);
    assert_eq!(files(&state), ["proven", "quarantined"]);
    drop(trials);
    let next = reopen_in(state.path(), BUILD);
    assert_eq!(next.state_of(Fx::Zap), TrialState::Quarantined);
}

/// `kokectl effects reset` takes an effect (or all) of this build out of the quarantine:
/// its next use is a trial again.
#[test]
fn a_reset_ends_the_quarantine() {
    let state = tempfile::tempdir().unwrap();
    let mut trials = open_in(state.path(), BUILD);
    trials.admit(Fx::Zap, at(0));
    trials.admit(Fx::Expo, at(0));
    trials.device_lost();
    assert_eq!(trials.reset(Some(Fx::Cube.into())), []);
    assert_eq!(trials.reset(Some(Fx::Zap.into())), [Fx::Zap.into()]);
    assert_eq!(trials.state_of(Fx::Zap), TrialState::Untried);
    assert_eq!(trials.state_of(Fx::Expo), TrialState::Quarantined);
    assert_eq!(trials.admit(Fx::Zap, at(0)), Admission::Allowed);
    assert!(files(&state).contains(&"zap".to_owned()));
    assert_eq!(trials.reset(None), [Fx::Expo.into()]);
    drop(trials);
    let next = reopen_in(state.path(), BUILD);
    assert_eq!(next.state_of(Fx::Expo), TrialState::Untried);
}

/// A marker left behind (the session ended during the trial: a real loss under
/// `--debug-exit-on-real-loss`, or one the kernel cannot prove ended, exits; ADR-021
/// decision 11) quarantines its effect of its build at the next start, and goes.
#[test]
fn a_marker_left_behind_quarantines_its_effect() {
    let state = tempfile::tempdir().unwrap();
    let mut trials = open_in(state.path(), BUILD);
    trials.admit(Fx::Zap, at(0));
    trials.used(Fx::Zap, GpuPoint::new(1));
    drop(trials);
    assert_eq!(files(&state), ["zap"]);

    let next = reopen_in(state.path(), BUILD);
    assert_eq!(next.state_of(Fx::Zap), TrialState::Quarantined);
    assert_eq!(files(&state), ["quarantined"]);
}

/// The proof was written and the session ended before the marker went: the marker only
/// goes, nothing is quarantined.
#[test]
fn a_marker_whose_proof_was_written_only_goes() {
    let state = tempfile::tempdir().unwrap();
    let dir = trial_dir(&state);
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("proven"),
        format!("kokewm trial proven 1\nzap {BUILD}\n"),
    )
    .unwrap();
    fs::write(
        dir.join("zap"),
        format!(
            "kokewm trial marker 1\nbuild={BUILD}\neffect=zap\ngeneration=1\npid=1\nstarted=0\n"
        ),
    )
    .unwrap();
    let trials = open_in(state.path(), BUILD);
    assert_eq!(trials.state_of(Fx::Zap), TrialState::Proven);
    assert_eq!(files(&state), ["proven"]);
}

/// A marker of another build quarantines that build's effect, not this one's.
#[test]
fn a_marker_of_another_build_quarantines_that_builds_effect() {
    let state = tempfile::tempdir().unwrap();
    let mut old = open_in(state.path(), OTHER_BUILD);
    old.admit(Fx::Zap, at(0));
    drop(old);
    let trials = reopen_in(state.path(), BUILD);
    assert_eq!(trials.state_of(Fx::Zap), TrialState::Untried);
    assert_eq!(
        read(&state, "quarantined"),
        format!("kokewm trial quarantined 1\nzap {OTHER_BUILD}\n")
    );
}

/// A marker that cannot be read quarantines the effect of its file's name for this build;
/// a file of no effect's name stays (with a WARN); a temporary file left by a crash goes.
#[test]
fn unreadable_markers_quarantine_the_effect_they_name() {
    let state = tempfile::tempdir().unwrap();
    let dir = trial_dir(&state);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("zap"), "kokewm trial mark").unwrap();
    fs::write(dir.join("expo"), "kokewm trial marker 1\nbuild=\n").unwrap();
    fs::write(dir.join("notes"), "mine").unwrap();
    fs::write(dir.join(".zap.tmp"), "half").unwrap();
    let trials = open_in(state.path(), BUILD);
    assert_eq!(trials.state_of(Fx::Zap), TrialState::Quarantined);
    assert_eq!(trials.state_of(Fx::Expo), TrialState::Quarantined);
    assert_eq!(trials.state_of(Fx::Cube), TrialState::Untried);
    assert_eq!(files(&state), ["notes", "quarantined"]);
}

/// A marker the process may not read is as unreadable as a torn one: its effect is
/// quarantined, and the markers stay on (m4-plan G8: "読めない" markers are left markers).
#[test]
fn a_marker_that_cannot_be_opened_quarantines_its_effect() {
    if rustix::process::geteuid().is_root() {
        return;
    }
    let state = tempfile::tempdir().unwrap();
    let dir = trial_dir(&state);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("zap"), "kokewm trial marker 1\n").unwrap();
    fs::set_permissions(dir.join("zap"), fs::Permissions::from_mode(0o000)).unwrap();
    let trials = open_in(state.path(), BUILD);
    assert_eq!(trials.markers(), Markers::On);
    assert_eq!(trials.state_of(Fx::Zap), TrialState::Quarantined);
    assert_eq!(files(&state), ["quarantined"]);
}

/// A marker that cannot be read is quarantined even when this build's effect of its name
/// was proven: only a whole marker of a proven trial merely goes (ADR-027 decision 13 and
/// its addendum's 6, J-885; CP-M4-2 K3-01).
#[test]
fn a_damaged_marker_quarantines_a_proven_effect() {
    let whole = format!(
        "kokewm trial marker 1\nbuild={BUILD}\neffect=cube\ngeneration=1\npid=1\nstarted=0\n"
    );
    let state = tempfile::tempdir().unwrap();
    let dir = trial_dir(&state);
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("proven"),
        format!("kokewm trial proven 1\nzap {BUILD}\nexpo {BUILD}\ncube {BUILD}\n"),
    )
    .unwrap();
    fs::write(dir.join("zap"), "kokewm trial mark").unwrap();
    fs::write(dir.join("expo"), whole.replace("effect=cube", "effect=zap")).unwrap();
    fs::write(dir.join("cube"), &whole).unwrap();
    let trials = open_in(state.path(), BUILD);
    assert_eq!(trials.state_of(Fx::Zap), TrialState::Quarantined, "torn");
    assert_eq!(
        trials.state_of(Fx::Expo),
        TrialState::Quarantined,
        "of another effect"
    );
    assert_eq!(trials.state_of(Fx::Cube), TrialState::Proven, "whole");
    assert_eq!(files(&state), ["proven", "quarantined"]);
}

/// A marker the process may not read is quarantined though its effect was proven
/// (CP-M4-2 K3-01).
#[test]
fn an_unreadable_marker_quarantines_a_proven_effect() {
    if rustix::process::geteuid().is_root() {
        return;
    }
    let state = tempfile::tempdir().unwrap();
    let dir = trial_dir(&state);
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("proven"),
        format!("kokewm trial proven 1\nzap {BUILD}\n"),
    )
    .unwrap();
    fs::write(
        dir.join("zap"),
        format!(
            "kokewm trial marker 1\nbuild={BUILD}\neffect=zap\ngeneration=1\npid=1\nstarted=0\n"
        ),
    )
    .unwrap();
    fs::set_permissions(dir.join("zap"), fs::Permissions::from_mode(0o000)).unwrap();
    let trials = open_in(state.path(), BUILD);
    assert_eq!(trials.state_of(Fx::Zap), TrialState::Quarantined);
    assert_eq!(files(&state), ["proven", "quarantined"]);
}

/// Damaged record files keep what they can; one of another kind is not used.
#[test]
fn damaged_records_keep_what_they_can() {
    let state = tempfile::tempdir().unwrap();
    let dir = trial_dir(&state);
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("proven"),
        format!("kokewm trial proven 1\nzap {BUILD}\n???\n"),
    )
    .unwrap();
    fs::write(
        dir.join("quarantined"),
        format!("kokewm trial proven 1\nexpo {BUILD}\n"),
    )
    .unwrap();
    let trials = open_in(state.path(), BUILD);
    assert_eq!(trials.state_of(Fx::Zap), TrialState::Proven);
    assert_eq!(trials.state_of(Fx::Expo), TrialState::Untried);
}

/// The directories the first start makes survive a power cut: each one's parent is synced
/// after it is made (ADR-027's addendum 6; CP-M4-2 K3-02). A start that finds them makes
/// and syncs nothing.
#[test]
fn a_new_trial_directory_is_made_durably() {
    let root = tempfile::tempdir().unwrap();
    let state = root.path().join("state");
    let trials = open_in(&state, BUILD);
    assert_eq!(trials.markers(), Markers::On);
    assert_eq!(
        trials.take_ops(),
        [
            FsOp::SyncParent("state".into()),
            FsOp::SyncParent("trial".into())
        ]
    );
    drop(trials);
    let again = reopen_in(&state, BUILD);
    assert_eq!(again.take_ops(), []);
}

/// One kokeWM at a time holds the trial directory; another keeps the heavy effects off.
#[test]
fn a_second_kokewm_cannot_hold_the_trial_directory() {
    let state = tempfile::tempdir().unwrap();
    let first = open_in(state.path(), BUILD);
    let mut second = open_in(state.path(), BUILD);
    assert_eq!(second.markers(), Markers::Off(MarkersOff::Held));
    assert_eq!(second.admit(Fx::Zap, at(0)), Admission::Unavailable);
    assert_eq!(files(&state), Vec::<String>::new());
    drop(first);
    let third = reopen_in(state.path(), BUILD);
    assert_eq!(third.markers(), Markers::On);
}

/// The lock is the open file's: a child that another thread forked shares it until it execs
/// (`posix_spawn` and `fork` copy the descriptor; `O_CLOEXEC` closes it only at the exec), so
/// right after a session's markers were dropped the directory can still be held for a moment
/// (the tests of this process spawn children all the while). A next session of the tests
/// waits that out; it never takes a directory that stays held.
#[test]
fn a_next_session_waits_out_a_forked_childs_copy_of_the_lock() {
    let state = tempfile::tempdir().unwrap();
    let mut trials = open_in(state.path(), BUILD);
    use_and_show(&mut trials, Fx::Zap, 1, at(0));
    trials.tick(after(at(0), PROVEN_AFTER));
    let child = trials.lock_copy().expect("the markers are kept");
    drop(trials);
    assert_eq!(
        open_in(state.path(), BUILD).markers(),
        Markers::Off(MarkersOff::Held),
        "the child's copy holds the lock"
    );
    let exec = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        drop(child);
    });
    let next = reopen_in(state.path(), BUILD);
    exec.join().unwrap();
    assert_eq!(next.markers(), Markers::On);
    assert_eq!(next.state_of(Fx::Zap), TrialState::Proven);
}

/// Without a state directory, or one that cannot be made or written, or without a build
/// ID, the heavy effects stay off; nothing bypasses that but the flag.
#[test]
fn without_a_writable_state_directory_the_heavy_effects_stay_off() {
    let mut none: Trials<Fx> = Trials::open(TrialPlace {
        state: None,
        bypass: false,
        build: build(BUILD),
    });
    assert_eq!(none.markers(), Markers::Off(MarkersOff::NoStateDir));
    assert_eq!(none.admit(Fx::Zap, at(0)), Admission::Unavailable);

    let state = tempfile::tempdir().unwrap();
    let mut unbuilt: Trials<Fx> = Trials::open(TrialPlace {
        state: Some(state.path()),
        bypass: false,
        build: None,
    });
    assert_eq!(unbuilt.markers(), Markers::Off(MarkersOff::NoBuildId));
    assert_eq!(unbuilt.admit(Fx::Zap, at(0)), Admission::Unavailable);

    let file = state.path().join("a-file");
    fs::write(&file, "").unwrap();
    let mut blocked = open_in(&file, BUILD);
    assert!(matches!(
        blocked.markers(),
        Markers::Off(MarkersOff::Failed(_))
    ));
    assert_eq!(blocked.admit(Fx::Zap, at(0)), Admission::Unavailable);
}

/// A trial directory that can be held but not written: the first marker fails, the
/// markers go off, and no effect is used.
#[test]
fn a_marker_that_cannot_be_written_turns_the_markers_off() {
    if rustix::process::geteuid().is_root() {
        return;
    }
    let state = tempfile::tempdir().unwrap();
    let dir = trial_dir(&state);
    fs::create_dir_all(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).unwrap();
    let mut trials = open_in(state.path(), BUILD);
    assert_eq!(trials.markers(), Markers::On);
    assert_eq!(trials.admit(Fx::Zap, at(0)), Admission::Unavailable);
    assert!(matches!(
        trials.markers(),
        Markers::Off(MarkersOff::Failed(_))
    ));
    assert_eq!(trials.admit(Fx::Expo, at(0)), Admission::Unavailable);
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(files(&state), Vec::<String>::new());
}

/// `--debug-no-trial-markers` uses every effect and touches no file, even without a state
/// directory.
#[test]
fn the_flag_bypasses_the_markers() {
    let state = tempfile::tempdir().unwrap();
    for place in [Some(state.path()), None] {
        let mut trials: Trials<Fx> = Trials::open(TrialPlace {
            state: place,
            bypass: true,
            build: build(BUILD),
        });
        assert_eq!(trials.markers(), Markers::Bypassed);
        assert_eq!(trials.admit(Fx::Zap, at(0)), Admission::Allowed);
        trials.used(Fx::Zap, GpuPoint::new(1));
        trials.device_lost();
        assert_eq!(trials.admit(Fx::Zap, at(0)), Admission::Allowed);
    }
    assert!(!trial_dir(&state).exists());
}

/// Proofs and quarantines are a build's: a new build tries every effect again.
#[test]
fn a_new_build_tries_again() {
    let state = tempfile::tempdir().unwrap();
    let mut trials = open_in(state.path(), BUILD);
    use_and_show(&mut trials, Fx::Cube, 1, at(0));
    trials.tick(after(at(0), PROVEN_AFTER));
    trials.admit(Fx::Zap, at(0));
    trials.device_lost();
    drop(trials);

    let mut next = reopen_in(state.path(), OTHER_BUILD);
    assert_eq!(next.state_of(Fx::Cube), TrialState::Untried);
    assert_eq!(next.state_of(Fx::Zap), TrialState::Untried);
    assert_eq!(next.admit(Fx::Zap, at(0)), Admission::Allowed);
    assert!(read(&state, "zap").contains(&format!("build={OTHER_BUILD}")));
}

/// A build ID made from the executable's stamp names the markers like any other.
#[test]
fn a_stamped_build_keeps_markers_too() {
    let state = tempfile::tempdir().unwrap();
    let stamp = ExeStamp {
        dev: 1,
        ino: 2,
        size: 3,
        mtime: 4,
        mtime_nsec: 5,
    };
    let mut trials: Trials<Fx> = Trials::open(TrialPlace {
        state: Some(state.path()),
        bypass: false,
        build: BuildId::of(super::UNKNOWN, || Ok(stamp)),
    });
    assert_eq!(trials.admit(Fx::Zap, at(0)), Admission::Allowed);
    assert!(read(&state, "zap").contains("build=exe-1-2-3-4.000000005"));
}

/// Whether an effect may be used is known without writing its marker (the switcher's keys
/// follow it: ADR-027 decision 12): yes while the markers are bypassed, or kept and the
/// effect is not quarantined (untried, on trial, proven); never while they are off.
#[test]
fn whether_an_effect_may_be_used_is_known_without_a_marker() {
    let state = tempfile::tempdir().unwrap();
    let mut trials = open_in(state.path(), BUILD);
    assert!(trials.may_admit(Fx::Zap));
    assert_eq!(files(&state), Vec::<String>::new(), "no marker written");
    trials.admit(Fx::Zap, at(0));
    assert!(trials.may_admit(Fx::Zap));
    trials.device_lost();
    assert!(!trials.may_admit(Fx::Zap));
    assert!(trials.may_admit(Fx::Expo));
    trials.reset(Some(TrialKey::Builtin(Fx::Zap)));
    assert!(trials.may_admit(Fx::Zap));

    let off: Trials<Fx> = Trials::open(TrialPlace {
        state: None,
        bypass: false,
        build: build(BUILD),
    });
    assert!(!off.may_admit(Fx::Zap));
    let bypassed: Trials<Fx> = Trials::open(TrialPlace {
        state: None,
        bypass: true,
        build: None,
    });
    assert!(bypassed.may_admit(Fx::Zap));
}

/// A user's shader (m7-plan 4.7): its key, the SHA-256 of its declared words.
const SHADER: [u8; 32] = [0x5a; 32];
const OTHER_SHADER: [u8; 32] = [0x0f; 32];

fn user(key: [u8; 32]) -> TrialKey<Fx> {
    TrialKey::User(key)
}

/// The marker's file name of `key`: `user-` and its 64 lowercase hex digits.
fn user_file(key: [u8; 32]) -> String {
    let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
    format!("user-{hex}")
}

/// A user shader's first use writes its marker durably, named by its key, as a built-in's.
#[test]
fn a_user_shaders_first_use_writes_its_marker_by_its_key() {
    let state = tempfile::tempdir().unwrap();
    let mut trials = open_in(state.path(), BUILD);
    trials.take_ops();
    assert_eq!(trials.admit(user(SHADER), at(0)), Admission::Allowed);
    let name = user_file(SHADER);
    assert_eq!(trials.take_ops(), durable_write(&name));
    assert_eq!(trials.state_of(user(SHADER)), TrialState::Trying);
    assert_eq!(trials.state_of(user(OTHER_SHADER)), TrialState::Untried);
    assert!(read(&state, &name).contains(&format!("\neffect={name}\n")));
    assert_eq!(trials.admit(user(SHADER), at(5)), Admission::Allowed);
    assert_eq!(trials.take_ops(), Vec::new());
}

/// A user shader's trial is proven as a built-in's, and the proof holds at the next start.
#[test]
fn a_user_shaders_trial_is_proven_and_survives_the_session() {
    let state = tempfile::tempdir().unwrap();
    let mut trials = open_in(state.path(), BUILD);
    assert_eq!(trials.admit(user(SHADER), at(0)), Admission::Allowed);
    trials.used(user(SHADER), GpuPoint::new(3));
    trials.completed(GpuPoint::new(3), at(10));
    trials.presented(GpuPoint::new(3), at(12));
    trials.tick(after(at(12), PROVEN_AFTER));
    assert_eq!(trials.state_of(user(SHADER)), TrialState::Proven);
    assert_eq!(
        read(&state, "users-proven"),
        format!("kokewm trial proven 1\n{} {BUILD}\n", user_file(SHADER))
    );
    assert_eq!(
        files(&state),
        ["users-proven"],
        "the users' own file (CXR5-1)"
    );
    drop(trials);
    let next = reopen_in(state.path(), BUILD);
    assert_eq!(next.state_of(user(SHADER)), TrialState::Proven);
    assert_eq!(next.quarantined_users(), Vec::<[u8; 32]>::new());
}

/// A loss during a user shader's trial quarantines it at once, with the built-ins on trial.
#[test]
fn a_loss_during_a_user_shaders_trial_quarantines_it() {
    let state = tempfile::tempdir().unwrap();
    let mut trials = open_in(state.path(), BUILD);
    trials.admit(user(SHADER), at(0));
    trials.admit(Fx::Zap, at(0));
    trials.device_lost();
    assert_eq!(trials.state_of(user(SHADER)), TrialState::Quarantined);
    assert_eq!(trials.state_of(Fx::Zap), TrialState::Quarantined);
    assert_eq!(trials.admit(user(SHADER), at(1)), Admission::Quarantined);
    assert!(!trials.may_admit(user(SHADER)));
    assert_eq!(trials.quarantined_users(), [SHADER]);
    assert_eq!(files(&state), ["quarantined", "users-quarantined"]);
    assert_eq!(
        read(&state, "quarantined"),
        format!("kokewm trial quarantined 1\nzap {BUILD}\n"),
        "the built-ins' alone (CXR5-1)"
    );
}

/// A user shader's marker left behind quarantines its key at the next start, before any
/// declaration is received: the start alone tells it from its file's name.
#[test]
fn a_user_marker_left_behind_quarantines_its_key_at_the_next_start() {
    let state = tempfile::tempdir().unwrap();
    let mut trials = open_in(state.path(), BUILD);
    trials.admit(user(SHADER), at(0));
    trials.used(user(SHADER), GpuPoint::new(1));
    drop(trials);
    assert_eq!(files(&state), [user_file(SHADER)]);

    let mut next = reopen_in(state.path(), BUILD);
    assert_eq!(next.quarantined_users(), [SHADER]);
    assert_eq!(next.state_of(user(SHADER)), TrialState::Quarantined);
    assert_eq!(next.state_of(user(OTHER_SHADER)), TrialState::Untried);
    assert_eq!(next.admit(user(SHADER), at(0)), Admission::Quarantined);
    assert_eq!(files(&state), ["users-quarantined"]);
    assert_eq!(
        read(&state, "users-quarantined"),
        format!(
            "kokewm trial quarantined 1\n{} {BUILD}\n",
            user_file(SHADER)
        )
    );
}

/// A user shader's marker that cannot be read quarantines the key of its file's name, as a
/// built-in's does, even when that key was proven.
#[test]
fn an_unreadable_user_marker_quarantines_its_key() {
    let state = tempfile::tempdir().unwrap();
    let dir = trial_dir(&state);
    fs::create_dir_all(&dir).unwrap();
    let name = user_file(SHADER);
    fs::write(
        dir.join("proven"),
        format!("kokewm trial proven 1\n{name} {BUILD}\n"),
    )
    .unwrap();
    fs::write(dir.join(&name), "kokewm trial mark").unwrap();
    let trials = open_in(state.path(), BUILD);
    assert_eq!(trials.state_of(user(SHADER)), TrialState::Quarantined);
    assert_eq!(trials.quarantined_users(), [SHADER]);
}

/// A file in the user shaders' namespace whose name is no key's (a digit too few, uppercase
/// hex, no digits) is as unreadable a marker, but names no key: it goes, with a WARN, and
/// quarantines nothing; a file of no name of the markers' stays.
#[test]
fn a_malformed_user_marker_name_goes_and_quarantines_nothing() {
    let state = tempfile::tempdir().unwrap();
    let dir = trial_dir(&state);
    fs::create_dir_all(&dir).unwrap();
    let good = user_file(SHADER);
    let short = good[..good.len() - 1].to_owned();
    let upper = format!("user-{}", "5A".repeat(32));
    let marker = |effect: &str| {
        format!(
            "kokewm trial marker 1\nbuild={BUILD}\neffect={effect}\ngeneration=1\npid=1\nstarted=0\n"
        )
    };
    for name in [&short, &upper, "user-"] {
        fs::write(dir.join(name), marker(name)).unwrap();
    }
    fs::write(dir.join("notes"), "mine").unwrap();
    let trials = open_in(state.path(), BUILD);
    assert_eq!(trials.quarantined_users(), Vec::<[u8; 32]>::new());
    assert_eq!(trials.state_of(user(SHADER)), TrialState::Untried);
    assert_eq!(files(&state), ["notes"]);
}

/// `effects reset` with no name takes the user shaders' keys out of the quarantine too; with
/// a key, that one alone.
#[test]
fn a_reset_takes_user_shaders_out_of_the_quarantine() {
    let state = tempfile::tempdir().unwrap();
    let mut trials = open_in(state.path(), BUILD);
    trials.admit(user(SHADER), at(0));
    trials.admit(user(OTHER_SHADER), at(0));
    trials.admit(Fx::Zap, at(0));
    trials.device_lost();
    let mut quarantined = trials.quarantined_users();
    quarantined.sort();
    assert_eq!(quarantined, [OTHER_SHADER, SHADER]);

    assert_eq!(trials.reset(Some(user(SHADER))), [user(SHADER)]);
    assert_eq!(trials.quarantined_users(), [OTHER_SHADER]);
    assert_eq!(trials.state_of(Fx::Zap), TrialState::Quarantined);

    let mut released = trials.reset(None);
    released.sort();
    assert_eq!(released, [TrialKey::Builtin(Fx::Zap), user(OTHER_SHADER)]);
    assert_eq!(trials.quarantined_users(), Vec::<[u8; 32]>::new());
    assert_eq!(trials.admit(user(SHADER), at(1)), Admission::Allowed);
    drop(trials);
    let next = reopen_in(state.path(), BUILD);
    assert_eq!(next.state_of(user(OTHER_SHADER)), TrialState::Untried);
    // The marker of the shader admitted after the reset was left: quarantined again.
    assert_eq!(next.quarantined_users(), [SHADER]);
}

/// Proofs and quarantines of user shaders are a build's, as the built-ins' are.
#[test]
fn a_new_build_tries_a_user_shader_again() {
    let state = tempfile::tempdir().unwrap();
    let mut trials = open_in(state.path(), BUILD);
    trials.admit(user(SHADER), at(0));
    trials.device_lost();
    drop(trials);
    let mut next = reopen_in(state.path(), OTHER_BUILD);
    assert_eq!(next.quarantined_users(), Vec::<[u8; 32]>::new());
    assert_eq!(next.admit(user(SHADER), at(0)), Admission::Allowed);
}

/// The environment variable that makes [`sigkill_child_holds_a_user_trial`] the child of
/// [`a_session_killed_during_a_user_trial_quarantines_it`]: the state directory to use.
const CHILD_STATE: &str = "KOKEWM_TEST_TRIAL_CHILD_STATE";

/// Not a test of its own: in a child of
/// [`a_session_killed_during_a_user_trial_quarantines_it`] (with [`CHILD_STATE`] set), puts a
/// user shader on trial and waits to be killed (60 s at most). Alone, it does nothing.
#[test]
fn sigkill_child_holds_a_user_trial() {
    let Some(state) = std::env::var_os(CHILD_STATE) else {
        return;
    };
    let mut trials = open_in(Path::new(&state), BUILD);
    assert_eq!(trials.admit(user(SHADER), at(0)), Admission::Allowed);
    trials.used(user(SHADER), GpuPoint::new(1));
    std::thread::sleep(Duration::from_secs(60));
}

/// A session SIGKILLed between a user shader's marker and its proof (m7-plan 4.7's G5 gate):
/// the next start quarantines the shader's key from the marker alone.
#[test]
fn a_session_killed_during_a_user_trial_quarantines_it() {
    let state = tempfile::tempdir().unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "app::trial::tests::sigkill_child_holds_a_user_trial",
            "--test-threads=1",
            "--quiet",
        ])
        .env(CHILD_STATE, state.path())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let marker = trial_dir(&state).join(user_file(SHADER));
    let mut waited = Duration::ZERO;
    while !marker.exists() && waited < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(10));
        waited += Duration::from_millis(10);
    }
    let exists = marker.exists();
    child.kill().unwrap();
    let status = child.wait().unwrap();
    assert!(exists, "the child wrote the marker");
    use std::os::unix::process::ExitStatusExt as _;
    assert_eq!(status.signal(), Some(9), "the child was SIGKILLed");
    assert_eq!(files(&state), [user_file(SHADER)]);

    let mut next = reopen_in(state.path(), BUILD);
    assert_eq!(next.quarantined_users(), [SHADER]);
    assert_eq!(next.admit(user(SHADER), at(0)), Admission::Quarantined);
    assert_eq!(files(&state), ["users-quarantined"]);
    next.reset(None);
    assert_eq!(next.admit(user(SHADER), at(0)), Admission::Allowed);
}

/// A session killed after a user shader's proof and before its marker's removal: the next
/// start only removes the marker; killed during another's marker write (its temporary file
/// left): nothing is quarantined; the built-ins' (M6) marker and record read as before. The
/// user shader's line in the built-ins' `proven` (an earlier M7 build's) moves to its own file
/// (CXR5-1).
#[test]
fn a_user_marker_whose_proof_was_written_only_goes() {
    let state = tempfile::tempdir().unwrap();
    let dir = trial_dir(&state);
    fs::create_dir_all(&dir).unwrap();
    let name = user_file(SHADER);
    let marker = |effect: &str, build: &str| {
        format!(
            "kokewm trial marker 1\nbuild={build}\neffect={effect}\ngeneration=1\npid=1\nstarted=0\n"
        )
    };
    fs::write(
        dir.join("proven"),
        format!("kokewm trial proven 1\n{name} {BUILD}\nexpo {BUILD}\n"),
    )
    .unwrap();
    fs::write(dir.join(&name), marker(&name, BUILD)).unwrap();
    let other = user_file(OTHER_SHADER);
    fs::write(dir.join(format!(".{other}.tmp")), "kokewm trial mar").unwrap();
    fs::write(dir.join("zap"), marker("zap", BUILD)).unwrap();
    let trials = open_in(state.path(), BUILD);
    assert_eq!(trials.state_of(user(SHADER)), TrialState::Proven);
    assert_eq!(trials.state_of(user(OTHER_SHADER)), TrialState::Untried);
    assert_eq!(trials.state_of(Fx::Expo), TrialState::Proven);
    assert_eq!(trials.state_of(Fx::Zap), TrialState::Quarantined);
    assert_eq!(trials.quarantined_users(), Vec::<[u8; 32]>::new());
    assert_eq!(files(&state), ["proven", "quarantined", "users-proven"]);
    assert_eq!(
        read(&state, "proven"),
        format!("kokewm trial proven 1\nexpo {BUILD}\n")
    );
}

/// A record line of a user key in uppercase, of a wrong length, or a short `user-x` is
/// dropped; the well-formed ones are kept, per build.
#[test]
fn record_lines_of_no_users_key_are_dropped() {
    let state = tempfile::tempdir().unwrap();
    let dir = trial_dir(&state);
    fs::create_dir_all(&dir).unwrap();
    let good = user_file(SHADER);
    let upper = good.to_uppercase().replacen("USER-", "user-", 1);
    let short = &good[..good.len() - 2];
    fs::write(
        dir.join("quarantined"),
        format!(
            "kokewm trial quarantined 1\n{upper} {BUILD}\n{short} {BUILD}\nuser-x {BUILD}\n{good} {BUILD}\n{} {OTHER_BUILD}\n",
            user_file(OTHER_SHADER)
        ),
    )
    .unwrap();
    let mut trials = open_in(state.path(), BUILD);
    assert_eq!(trials.quarantined_users(), [SHADER]);
    assert_eq!(trials.reset(None), [user(SHADER)]);
    drop(trials);
    let next = reopen_in(state.path(), OTHER_BUILD);
    assert_eq!(next.quarantined_users(), [OTHER_SHADER]);
}

/// J-7562 widened (J-7657, J-7632; the user's question B5 as its recommendation settles it,
/// source A): an orderly end removes the markers of the trials no shown submission used (a
/// built-in admitted and never used, a user's shader used by a submission that never showed)
/// and keeps the marker of a trial a shown frame used (it did not end its 10 s); the next
/// start quarantines only that one.
#[test]
fn an_orderly_end_ends_the_trials_no_shown_frame_used() {
    let state = tempfile::tempdir().unwrap();
    let mut trials = open_in(state.path(), BUILD);
    assert_eq!(trials.admit(Fx::Zap, at(0)), Admission::Allowed);
    assert_eq!(trials.admit(user(SHADER), at(0)), Admission::Allowed);
    trials.used(user(SHADER), GpuPoint::new(1));
    trials.presented(GpuPoint::new(1), at(1));
    // A later submission's use that completed and never showed.
    assert_eq!(trials.admit(user(OTHER_SHADER), at(1)), Admission::Allowed);
    trials.used(user(OTHER_SHADER), GpuPoint::new(2));
    trials.completed(GpuPoint::new(2), at(2));
    trials.take_ops();
    trials.end_in_order();
    let ops = trials.take_ops();
    assert!(
        !ops.iter().any(|op| matches!(op, FsOp::Write(_))),
        "nothing is written: {ops:?}"
    );
    let mut removed: Vec<String> = (ops.into_iter())
        .filter_map(|op| match op {
            FsOp::Remove(name) => Some(name),
            _ => None,
        })
        .collect();
    removed.sort();
    let mut expected = vec!["zap".to_owned(), user_file(OTHER_SHADER)];
    expected.sort();
    assert_eq!(removed, expected);
    assert_eq!(files(&state), [user_file(SHADER)]);
    assert_eq!(trials.state_of(Fx::Zap), TrialState::Untried);
    assert_eq!(trials.state_of(user(SHADER)), TrialState::Trying);
    drop(trials);
    let next = reopen_in(state.path(), BUILD);
    assert_eq!(next.state_of(Fx::Zap), TrialState::Untried);
    assert_eq!(next.state_of(user(OTHER_SHADER)), TrialState::Untried);
    assert_eq!(next.quarantined_users(), [SHADER]);
}

/// The environment variable that makes [`orderly_end_child_holds_trials`] the child of
/// [`a_session_stopped_by_sigterm_does_not_quarantine_trials_never_shown`] and
/// [`a_session_killed_with_trials_never_shown_quarantines_them`]: the state directory.
const ORDERLY_CHILD_STATE: &str = "KOKEWM_TEST_TRIAL_ORDERLY_CHILD_STATE";

/// Loop data of [`orderly_end_child_holds_trials`]: the session's stop and its trials.
struct OrderlyChild {
    stop: crate::app::stop::SessionStop,
    trials: Trials<Fx>,
}

/// Not a test of its own: in a child (with [`ORDERLY_CHILD_STATE`] set, and SIGTERM blocked
/// from its start as kokewm blocks it before any thread: `env --block-signal`), holds three
/// trials as a session's exit leaves them (zap admitted for the windows the exit closes and
/// never used, a user's shader admitted and never drawn, another drawn by a shown frame), then
/// runs a loop with the session's signal source until it stops, and ends as the backends' exit
/// does: the trials end in order when the stop was orderly (`Runtime::stops_in_order`, the GPU
/// being done). Writes `ready` in the state directory once it waits. Alone, it does nothing.
#[test]
fn orderly_end_child_holds_trials() {
    use crate::app::stop::{SIGNALS, SessionSignals, SessionStop};
    let Some(state) = std::env::var_os(ORDERLY_CHILD_STATE) else {
        return;
    };
    let state = Path::new(&state);
    let mut event_loop: calloop::EventLoop<'static, OrderlyChild> =
        calloop::EventLoop::try_new().unwrap();
    let signals = SessionSignals::new(calloop::signals::Signals::new(&SIGNALS).unwrap());
    let args = ["kokewm", "--backend", "nested"].map(std::ffi::OsString::from);
    let config = crate::app::cli::LaunchConfig::parse(args).unwrap();
    let mut child = OrderlyChild {
        stop: SessionStop::new(&config, event_loop.get_signal()),
        trials: open_in(state, BUILD),
    };
    SessionStop::insert_sources(
        &event_loop.handle(),
        signals,
        // A parent that never signals does not leave the child behind.
        Some(Duration::from_secs(60)),
        |c| &mut c.stop,
        |_| {},
    )
    .unwrap();
    assert_eq!(child.trials.admit(Fx::Zap, at(0)), Admission::Allowed);
    assert_eq!(
        child.trials.admit(user(OTHER_SHADER), at(0)),
        Admission::Allowed
    );
    assert_eq!(child.trials.admit(user(SHADER), at(0)), Admission::Allowed);
    child.trials.used(user(SHADER), GpuPoint::new(1));
    child.trials.completed(GpuPoint::new(1), at(1));
    child.trials.presented(GpuPoint::new(1), at(1));
    fs::write(state.join("ready"), b"").unwrap();
    event_loop
        .run(None, &mut child, |c| c.stop.after_iteration(|| false))
        .unwrap();
    if child.stop.is_orderly() {
        child.trials.end_in_order();
    }
}

/// Starts [`orderly_end_child_holds_trials`] on `state`, SIGTERM blocked from its start, and
/// waits until it holds its trials.
fn orderly_child(state: &TempDir) -> std::process::Child {
    let mut child = std::process::Command::new("env")
        .arg("--block-signal=TERM")
        .arg(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "app::trial::tests::orderly_end_child_holds_trials",
            "--test-threads=1",
            "--quiet",
        ])
        .env(ORDERLY_CHILD_STATE, state.path())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let ready = state.path().join("ready");
    let mut waited = Duration::ZERO;
    while !ready.exists() && waited < Duration::from_secs(30) {
        if let Ok(Some(status)) = child.try_wait() {
            panic!("the child ended before it held its trials: {status}");
        }
        std::thread::sleep(Duration::from_millis(10));
        waited += Duration::from_millis(10);
    }
    if !ready.exists() {
        let _ = child.kill();
        let _ = child.wait();
        panic!("the child did not hold its trials within 30 s");
    }
    child
}

/// B5 (source A): a session stopped by SIGTERM through the session's signal source (an
/// orderly stop, as a logout's SIGHUP or the exit binding's) leaves no marker of the trials no shown
/// frame used, built-in and user's alike: the next start quarantines neither (the close
/// effect of the windows the exit closed stays usable); the trial a shown frame used is
/// quarantined as before.
#[test]
fn a_session_stopped_by_sigterm_does_not_quarantine_trials_never_shown() {
    use std::os::unix::process::ExitStatusExt as _;
    let state = tempfile::tempdir().unwrap();
    let mut child = orderly_child(&state);
    let pid = nix::unistd::Pid::from_raw(i32::try_from(child.id()).unwrap());
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGTERM).unwrap();
    let status = child.wait().unwrap();
    assert!(
        status.success(),
        "the child ended in order: {status} ({:?})",
        status.signal()
    );
    assert_eq!(files(&state), [user_file(SHADER)]);

    let next = reopen_in(state.path(), BUILD);
    assert_eq!(next.state_of(Fx::Zap), TrialState::Untried);
    assert_eq!(next.state_of(user(OTHER_SHADER)), TrialState::Untried);
    assert_eq!(next.quarantined_users(), [SHADER]);
}

/// B5: a session SIGKILLed with the same trials leaves every marker: the next start
/// quarantines each, the never-used zap too (a crash, a kill or a device loss still
/// quarantines).
#[test]
fn a_session_killed_with_trials_never_shown_quarantines_them() {
    use std::os::unix::process::ExitStatusExt as _;
    let state = tempfile::tempdir().unwrap();
    let mut child = orderly_child(&state);
    child.kill().unwrap();
    let status = child.wait().unwrap();
    assert_eq!(status.signal(), Some(9), "the child was SIGKILLed");
    let mut left = files(&state);
    left.sort();
    let mut expected = vec!["zap".to_owned(), user_file(OTHER_SHADER), user_file(SHADER)];
    expected.sort();
    assert_eq!(left, expected);

    let next = reopen_in(state.path(), BUILD);
    assert_eq!(next.state_of(Fx::Zap), TrialState::Quarantined);
    let mut quarantined = next.quarantined_users();
    quarantined.sort();
    let mut users = vec![SHADER, OTHER_SHADER];
    users.sort();
    assert_eq!(quarantined, users);
}

/// CXR5-1, AU-S-1: the user shaders' records are files of their own (`users-proven`,
/// `users-quarantined`) that an earlier build (m3, M3–M6) never reads or rewrites: its rewrite
/// of the shared `quarantined` and `proven` with its built-ins' lines alone (its own text, as
/// its settle, loss, proof or reset writes them) leaves the user shader this build quarantined
/// after a loss quarantined, and the one it proved proven, when the same build starts again.
#[test]
fn an_earlier_builds_rewrite_of_the_shared_records_keeps_the_user_shaders_records() {
    let state = tempfile::tempdir().unwrap();
    let mut trials = open_in(state.path(), BUILD);
    assert_eq!(trials.admit(user(OTHER_SHADER), at(0)), Admission::Allowed);
    trials.used(user(OTHER_SHADER), GpuPoint::new(1));
    trials.completed(GpuPoint::new(1), at(1));
    trials.presented(GpuPoint::new(1), at(1));
    trials.tick(after(at(1), PROVEN_AFTER));
    assert_eq!(trials.state_of(user(OTHER_SHADER)), TrialState::Proven);
    trials.admit(user(SHADER), at(20_000));
    trials.admit(Fx::Zap, at(20_000));
    trials.device_lost();
    drop(trials);

    let dir = trial_dir(&state);
    fs::write(
        dir.join("quarantined"),
        format!("kokewm trial quarantined 1\nzap {BUILD}\n"),
    )
    .unwrap();
    fs::write(dir.join("proven"), "kokewm trial proven 1\n").unwrap();
    let next = reopen_in(state.path(), BUILD);
    assert_eq!(next.state_of(user(SHADER)), TrialState::Quarantined);
    assert_eq!(next.quarantined_users(), [SHADER]);
    assert_eq!(next.state_of(user(OTHER_SHADER)), TrialState::Proven);
    assert_eq!(next.state_of(Fx::Zap), TrialState::Quarantined);
}

/// CXR5-1: the user shaders' lines an earlier M7 build wrote into the shared record files move
/// to the users' own at the start (the directory held), so that an earlier build's next
/// rewrite cannot lose them; the shared files keep the built-ins' lines alone, in their order.
#[test]
fn user_lines_in_the_shared_records_move_to_the_users_files_at_the_start() {
    let state = tempfile::tempdir().unwrap();
    let dir = trial_dir(&state);
    fs::create_dir_all(&dir).unwrap();
    let (shader, other) = (user_file(SHADER), user_file(OTHER_SHADER));
    fs::write(
        dir.join("proven"),
        format!("kokewm trial proven 1\nzap {BUILD}\n{other} {BUILD}\ncube {BUILD}\n"),
    )
    .unwrap();
    fs::write(
        dir.join("quarantined"),
        format!("kokewm trial quarantined 1\n{shader} {BUILD}\nexpo {BUILD}\n"),
    )
    .unwrap();
    let trials = open_in(state.path(), BUILD);
    assert_eq!(trials.state_of(user(OTHER_SHADER)), TrialState::Proven);
    assert_eq!(trials.state_of(user(SHADER)), TrialState::Quarantined);
    assert_eq!(trials.state_of(Fx::Zap), TrialState::Proven);
    assert_eq!(trials.state_of(Fx::Expo), TrialState::Quarantined);
    assert_eq!(
        files(&state),
        ["proven", "quarantined", "users-proven", "users-quarantined"]
    );
    assert_eq!(
        read(&state, "proven"),
        format!("kokewm trial proven 1\nzap {BUILD}\ncube {BUILD}\n")
    );
    assert_eq!(
        read(&state, "quarantined"),
        format!("kokewm trial quarantined 1\nexpo {BUILD}\n")
    );
    assert_eq!(
        read(&state, "users-proven"),
        format!("kokewm trial proven 1\n{other} {BUILD}\n")
    );
    assert_eq!(
        read(&state, "users-quarantined"),
        format!("kokewm trial quarantined 1\n{shader} {BUILD}\n")
    );
}
