// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::collections::BTreeSet;
use std::fs;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Condvar, Mutex};

use koke_time::ManualClock;

/// Profiles of made-up monitors.
const WIDE: &[u8] = include_bytes!("../../../../koke-correction/tests/profiles/matrix-para.icc");
const NARROW: &[u8] =
    include_bytes!("../../../../koke-correction/tests/profiles/matrix-gamma-vcgt.icc");

const DP1: HeadId = HeadId(1);
const DP2: HeadId = HeadId(2);

type Changes = Vec<(HeadId, Option<Arc<Lut3>>)>;

struct Rig {
    dir: tempfile::TempDir,
    corrections: Corrections,
    woken: Receiver<()>,
}

impl Rig {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("a directory");
        let (wake, woken) = channel();
        let wake: Wake = Arc::new(move || {
            let _ = wake.send(());
        });
        Self {
            corrections: Corrections::new(dir.path().to_owned(), wake),
            dir,
            woken,
        }
    }

    fn write(&self, name: &str, bytes: &[u8]) {
        fs::write(self.dir.path().join(name), bytes).expect("written");
    }

    /// What changes with the heads of `wanted`, each with its monitor's serial and profile.
    fn follow(&mut self, wanted: &[(HeadId, &str, &str)]) -> Changes {
        let wanted: Vec<_> = (wanted.iter())
            .map(|(head, serial, name)| (*head, monitor(serial), profile(name)))
            .collect();
        let wanted = wanted
            .iter()
            .map(|(head, monitor, files)| (*head, monitor, files));
        self.corrections.follow(wanted, after(0))
    }

    /// [`Self::follow`] once the next thread is done.
    fn next(&mut self, wanted: &[(HeadId, &str, &str)]) -> Changes {
        self.woken
            .recv_timeout(Duration::from_secs(60))
            .expect("a thread is done");
        self.follow(wanted)
    }
}

/// `ms` after the tests' start.
fn after(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_secs(100) + Duration::from_millis(ms))
}

fn monitor(serial: &str) -> HeadIdentity {
    HeadIdentity {
        make: "Koke".into(),
        model: "Test".into(),
        serial: serial.into(),
        connector: "DP-1".into(),
    }
}

fn profile(name: &str) -> CorrectionFiles {
    CorrectionFiles {
        icc_profile: Some(name.into()),
        ..CorrectionFiles::default()
    }
}

fn baked(bytes: &[u8]) -> Lut3 {
    let profile = koke_correction::IccProfile::parse(bytes).expect("a profile");
    let correction = koke_correction::Correction {
        profile: Some(profile),
        ..Default::default()
    };
    correction.bake().expect("a LUT").expect("it corrects")
}

/// The only change: `head` is shown through this LUT.
fn only(changes: Changes, head: HeadId) -> Arc<Lut3> {
    match <[_; 1]>::try_from(changes) {
        Ok([(changed, Some(lut))]) if changed == head => lut,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_head_is_shown_through_its_profile_once_it_is_read() {
    let mut rig = Rig::new();
    rig.write("wide.icc", WIDE);
    let heads = [(DP1, "a", "wide.icc")];
    assert_eq!(rig.follow(&heads), [], "nothing is waited for");
    assert_eq!(*only(rig.next(&heads), DP1), baked(WIDE));
    assert_eq!(rig.follow(&heads), [], "no change is told twice");

    // Another file: the monitor keeps its LUT until that is read.
    rig.write("narrow.icc", NARROW);
    let heads = [(DP1, "a", "narrow.icc")];
    assert_eq!(rig.follow(&heads), []);
    assert_eq!(*only(rig.next(&heads), DP1), baked(NARROW));

    assert_eq!(
        rig.follow(&[]),
        [(DP1, None)],
        "the profile names no file any more"
    );
}

#[test]
fn heads_of_the_same_files_share_a_lut() {
    let mut rig = Rig::new();
    rig.write("wide.icc", WIDE);
    let heads = [(DP1, "a", "wide.icc"), (DP2, "b", "wide.icc")];
    assert_eq!(rig.follow(&heads), []);
    let changes = rig.next(&heads);
    let [(DP1, Some(one)), (DP2, Some(two))] = &changes[..] else {
        panic!("{changes:?}");
    };
    assert!(Arc::ptr_eq(one, two));
    // A monitor plugged in later has it at once.
    let heads = [(DP2, "b", "wide.icc"), (HeadId(3), "c", "wide.icc")];
    let changes = rig.follow(&heads);
    let [(HeadId(3), Some(three)), (DP1, None)] = &changes[..] else {
        panic!("{changes:?}");
    };
    assert!(Arc::ptr_eq(one, three));
    assert!(rig.woken.try_recv().is_err(), "the file was read once");
}

/// A monitor is never shown through the LUT of the one that was on its connector.
#[test]
fn another_monitor_on_the_connector_starts_uncorrected() {
    let mut rig = Rig::new();
    rig.write("wide.icc", WIDE);
    rig.write("narrow.icc", NARROW);
    assert_eq!(rig.follow(&[(DP1, "a", "wide.icc")]), []);
    only(rig.next(&[(DP1, "a", "wide.icc")]), DP1);
    let heads = [(DP1, "b", "narrow.icc")];
    assert_eq!(rig.follow(&heads), [(DP1, None)]);
    assert_eq!(*only(rig.next(&heads), DP1), baked(NARROW));
}

#[test]
fn a_reload_reads_the_files_again() {
    let mut rig = Rig::new();
    rig.write("monitor.icc", WIDE);
    let heads = [(DP1, "a", "monitor.icc")];
    rig.follow(&heads);
    let first = only(rig.next(&heads), DP1);

    // The same bytes: nothing is drawn anew.
    rig.corrections.read_again();
    assert_eq!(rig.follow(&heads), []);
    assert_eq!(rig.next(&heads), []);

    rig.write("monitor.icc", NARROW);
    rig.corrections.read_again();
    assert_eq!(rig.follow(&heads), []);
    let second = only(rig.next(&heads), DP1);
    assert_ne!(first, second);

    // A file that is broken now: the output is shown as it is.
    rig.write("monitor.icc", &WIDE[..200]);
    rig.corrections.read_again();
    assert_eq!(rig.follow(&heads), []);
    assert_eq!(rig.next(&heads), [(DP1, None)]);
}

/// A reload while a thread reads: what it read may be the file as it was.
#[test]
fn a_reload_during_a_reading_reads_once_more() {
    let mut rig = Rig::new();
    rig.write("monitor.icc", WIDE);
    let heads = [(DP1, "a", "monitor.icc")];
    rig.follow(&heads);
    rig.woken
        .recv_timeout(Duration::from_secs(60))
        .expect("it is read");
    // Read, but not taken yet.
    rig.write("monitor.icc", NARROW);
    rig.corrections.read_again();
    assert_eq!(rig.follow(&heads), [], "the old file's LUT is not shown");
    assert_eq!(*only(rig.next(&heads), DP1), baked(NARROW));
}

#[test]
fn files_that_cannot_be_used_are_refused_with_the_reason() {
    let dir = tempfile::tempdir().expect("a directory");
    let refused = |name: &str| {
        let refused = profile(name)
            .load(dir.path())
            .expect_err("it cannot be used");
        let whole = refused.to_string();
        let path = dir.path().join(name).display().to_string();
        whole
            .strip_prefix(&path)
            .expect("it names the file")
            .to_owned()
    };
    assert_eq!(
        refused("none.icc"),
        ": No such file or directory (os error 2)"
    );
    fs::create_dir(dir.path().join("dir.icc")).expect("made");
    assert_eq!(refused("dir.icc"), ": not a regular file");
    // One without a writer: opening it to read must not wait for one.
    let fifo = dir.path().join("fifo.icc");
    rustix::fs::mknodat(
        rustix::fs::CWD,
        &fifo,
        rustix::fs::FileType::Fifo,
        rustix::fs::Mode::RUSR,
        0,
    )
    .expect("made");
    assert_eq!(refused("fifo.icc"), ": not a regular file");
    let huge = fs::File::create(dir.path().join("huge.icc")).expect("made");
    huge.set_len(17 << 20).expect("grown");
    assert_eq!(refused("huge.icc"), ": more than 16 MiB");
    fs::write(dir.path().join("text.icc"), "not a profile").expect("written");
    assert_eq!(refused("text.icc"), ": it is not an ICC profile");
}

/// Swaps red and blue.
const SWAP: &str = "LUT_3D_SIZE 2\n0 0 0\n0 0 1\n0 1 0\n0 1 1\n1 0 0\n1 0 1\n1 1 0\n1 1 1\n";

#[test]
fn a_look_and_a_profile_make_one_lut() {
    let dir = tempfile::tempdir().expect("a directory");
    let write = |name: &str, bytes: &[u8]| {
        fs::write(dir.path().join(name), bytes).expect("written");
    };
    write("swap.cube", SWAP.as_bytes());
    write("wide.icc", WIDE);
    let look = CorrectionFiles {
        lut: Some("swap.cube".into()),
        icc_profile: None,
    };
    let alone = look.load(dir.path()).expect("read").expect("it corrects");
    let made = alone.apply([0.75, 0.5, 0.0]);
    assert!(
        made.iter()
            .zip([0.0, 0.5, 0.75])
            .all(|(a, b)| (a - b).abs() < 1e-4),
        "{made:?}"
    );

    let both = CorrectionFiles {
        icc_profile: Some("wide.icc".into()),
        ..look
    };
    let lut = both.load(dir.path()).expect("read").expect("it corrects");
    let node = [16, 32, 48].map(|n| f64::from(n) / 64.0);
    let [r, g, b] = node;
    assert_eq!(lut.apply(node), baked(WIDE).apply([b, g, r]));

    // One of them cannot be used: neither is, and the reason names it.
    write("swap.cube", &SWAP.as_bytes()[..32]);
    let refused = both.load(dir.path()).expect_err("it is cut short");
    let path = dir.path().join("swap.cube");
    assert_eq!(
        refused.to_string(),
        format!(
            "{}: it needs 8 colors for its LUT_3D_SIZE, and has 3",
            path.display()
        )
    );
}

/// `--check-config` runs before a session starts: it tells of every output's files, and waits
/// for none that do not come.
#[test]
fn a_check_tells_what_cannot_be_used_and_does_not_wait_long() {
    let dir = tempfile::tempdir().expect("a directory");
    fs::write(dir.path().join("wide.icc"), WIDE).expect("written");
    fs::write(dir.path().join("text.icc"), "not a profile").expect("written");
    let all = [
        profile("wide.icc"),
        profile("text.icc"),
        CorrectionFiles::default(),
        profile("text.icc"),
    ];
    let told = |patience| {
        let problems = check(dir.path(), &all, patience).into_iter();
        problems
            .map(|problem| problem.map(|e| e.to_string()))
            .collect::<Vec<_>>()
    };
    let text = dir.path().join("text.icc").display().to_string();
    let refused = format!("{text}: it is not an ICC profile");
    assert_eq!(
        told(Duration::from_secs(60)),
        [None, Some(refused.clone()), None, Some(refused)]
    );
    let late = told(Duration::ZERO).remove(0);
    let path = dir.path().join("wide.icc").display().to_string();
    assert_eq!(late, Some(format!("{path}: not read within 0 s")));
}

#[test]
fn files_that_leave_nothing_to_read_are_named_together() {
    let dir = tempfile::tempdir().expect("a directory");
    let gray = format!("LUT_3D_SIZE 2\n{}", "0.5 0.5 0.5\n".repeat(8));
    fs::write(dir.path().join("gray.cube"), gray).expect("written");
    fs::write(dir.path().join("wide.icc"), WIDE).expect("written");
    let files = CorrectionFiles {
        lut: Some("gray.cube".into()),
        icc_profile: Some("wide.icc".into()),
    };
    let refused = files.load(dir.path()).expect_err("it is all gray");
    let name = |name: &str| dir.path().join(name).display().to_string();
    assert_eq!(
        refused.to_string(),
        format!(
            "{} with {}: black and white would look the same with it",
            name("gray.cube"),
            name("wide.icc")
        )
    );
}

/// Readings that take until the test lets them go.
#[derive(Default)]
struct Shelf {
    state: Mutex<Shelved>,
    changed: Condvar,
}

#[derive(Default)]
struct Shelved {
    /// The profiles that threads began to read, in that order.
    begun: Vec<String>,
    reading: usize,
    /// The most that were read at once.
    most: usize,
    let_go: BTreeSet<String>,
    /// Every one is let go.
    open: bool,
}

impl Shelf {
    fn read(&self, files: &CorrectionFiles) -> Read {
        let name = files.icc_profile.clone().expect("a profile");
        let mut state = self.state.lock().unwrap();
        state.begun.push(name.clone());
        state.reading += 1;
        state.most = state.most.max(state.reading);
        self.changed.notify_all();
        let held = |state: &mut Shelved| !state.open && !state.let_go.contains(&name);
        drop(self.changed.wait_while(state, held).unwrap());
        std::thread::sleep(Duration::from_millis(2));
        self.state.lock().unwrap().reading -= 1;
        Ok(Some(
            Lut3::bake(2, |[r, g, b]| [1.0 - r, g, b]).expect("a LUT"),
        ))
    }

    fn change(&self, change: impl FnOnce(&mut Shelved)) {
        change(&mut self.state.lock().unwrap());
        self.changed.notify_all();
    }

    /// The profiles that threads began to read, once `count` were, by name.
    fn begun(&self, count: usize) -> Vec<String> {
        let state = self.state.lock().unwrap();
        let (state, waited) = (self.changed)
            .wait_timeout_while(state, Duration::from_secs(60), |state| {
                state.begun.len() < count
            })
            .unwrap();
        let mut begun = state.begun.clone();
        assert!(!waited.timed_out(), "only {begun:?}");
        begun.sort();
        begun
    }
}

/// [`Corrections`] that read from a shelf.
struct Slow {
    shelf: Arc<Shelf>,
    corrections: Corrections,
    woken: Receiver<()>,
}

impl Slow {
    fn new() -> Self {
        let shelf = Arc::new(Shelf::default());
        let (wake, woken) = channel();
        let wake: Wake = Arc::new(move || {
            let _ = wake.send(());
        });
        let read = {
            let shelf = shelf.clone();
            move |files: &CorrectionFiles| shelf.read(files)
        };
        Self {
            corrections: Corrections::reading_with(read, wake),
            shelf,
            woken,
        }
    }

    fn follow(&mut self, wanted: &[(HeadId, &str, &str)], now: MonoTime) -> Changes {
        let wanted: Vec<_> = (wanted.iter())
            .map(|(head, serial, name)| (*head, monitor(serial), profile(name)))
            .collect();
        let wanted = (wanted.iter()).map(|(head, monitor, files)| (*head, monitor, files));
        self.corrections.follow(wanted, now)
    }
}

impl Drop for Slow {
    fn drop(&mut self) {
        self.shelf.change(|state| state.open = true);
    }
}

/// Files on a dead mount fill the few places there are to read at, and make room after a while
/// (Codex C1); they themselves are read by one thread each, whatever is reloaded.
#[test]
fn files_that_do_not_come_hold_up_no_other_output() {
    let mut slow = Slow::new();
    let heads = [
        (DP1, "a", "stuck-1"),
        (DP2, "b", "stuck-2"),
        (HeadId(3), "c", "good"),
    ];
    assert_eq!(slow.follow(&heads, after(0)), []);
    assert_eq!(slow.shelf.begun(2), ["stuck-1", "stuck-2"]);
    let next = (slow.corrections.next_turn()).expect("a turn for the third");
    assert!(next > after(0) && next <= after(5000), "{next:?}");
    assert_eq!(slow.follow(&heads, after(1)), []);
    assert_eq!(slow.shelf.begun(2).len(), 2);

    slow.shelf.change(|state| {
        state.let_go.insert("good".into());
    });
    assert_eq!(slow.follow(&heads, next), []);
    let done = slow.woken.recv_timeout(Duration::from_secs(60));
    done.expect("the third is read");
    only(slow.follow(&heads, next), HeadId(3));
    assert_eq!(slow.corrections.next_turn(), None, "nothing waits");

    for s in 10..20 {
        slow.corrections.read_again();
        assert_eq!(slow.follow(&heads, after(s * 1000)), []);
        slow.woken.recv_timeout(Duration::from_secs(60)).unwrap();
    }
    let begun = slow.shelf.begun(13);
    for stuck in ["stuck-1", "stuck-2"] {
        assert_eq!(begun.iter().filter(|name| *name == stuck).count(), 1);
    }
}

/// The user looks for the file that does not come, and names another one again and again: no
/// thread is started for each, and what is no longer named when its turn comes is not read
/// (Codex C1).
#[test]
fn files_named_one_after_the_other_are_read_by_few_threads() {
    let mut slow = Slow::new();
    for n in 0..50 {
        let name = format!("stuck-{n}");
        slow.corrections.read_again();
        assert_eq!(slow.follow(&[(DP1, "a", &name)], after(n)), []);
    }
    let begun = slow.shelf.begun(2);
    assert_eq!(begun, ["stuck-0", "stuck-1"]);

    let next = (slow.corrections.next_turn()).expect("a turn for the last");
    assert_eq!(slow.follow(&[(DP1, "a", "stuck-49")], next), []);
    assert_eq!(slow.shelf.begun(3), ["stuck-0", "stuck-1", "stuck-49"]);
}

/// 32 outputs of the same files, and 12 of others: each file once, few at a time (Codex C1).
#[test]
fn a_check_reads_the_same_files_once_and_few_at_a_time() {
    let shelf = Arc::new(Shelf::default());
    shelf.change(|state| state.open = true);
    let read = {
        let shelf = shelf.clone();
        move |files: &CorrectionFiles| shelf.read(files)
    };
    let mut all = vec![profile("same"); 32];
    all.extend((0..12).map(|n| profile(&n.to_string())));

    let patience = Duration::from_secs(60);
    let problems = check_with(read, Path::new("/"), &all, patience, &MonotonicClock);

    assert_eq!(problems.len(), 44);
    assert!(problems.iter().all(Option::is_none), "{problems:?}");
    let begun = shelf.begun(13);
    assert_eq!(begun.iter().filter(|name| *name == "same").count(), 1);
    assert_eq!(begun.len(), 13);
    let most = shelf.state.lock().unwrap().most;
    assert!(most <= 2, "{most} at once");
}

/// Those that do not come are told of, and the ones after them are read all the same.
#[test]
fn a_check_reads_what_comes_after_files_that_do_not_come() {
    let shelf = Arc::new(Shelf::default());
    shelf.change(|state| {
        state.let_go.insert("good".into());
    });
    let read = {
        let shelf = shelf.clone();
        move |files: &CorrectionFiles| shelf.read(files)
    };
    let all = ["stuck-1", "stuck-2", "good"].map(profile);

    let patience = Duration::from_secs(2);
    let problems = check_with(read, Path::new("/"), &all, patience, &MonotonicClock);

    assert_eq!(
        told(problems),
        [late("/stuck-1", 2), late("/stuck-2", 2), None]
    );
    shelf.change(|state| state.open = true);
}

fn told(problems: Vec<Option<Rc<CorrectionError>>>) -> Vec<Option<String>> {
    (problems.into_iter())
        .map(|problem| problem.map(|e| e.to_string()))
        .collect()
}

fn late(path: &str, patience: u64) -> Option<String> {
    Some(format!("{path}: not read within {patience} s"))
}

/// The first files come at once, the others 8 and 12 s after the check began: the login waits
/// for 5 s in all, whatever came meanwhile (Codex C3).
#[test]
fn a_check_waits_no_longer_than_its_patience_in_all() {
    let clock = Arc::new(ManualClock::new(after(0)));
    let shelf = Arc::new(Shelf::default());
    let read = {
        let (clock, shelf) = (clock.clone(), shelf.clone());
        move |files: &CorrectionFiles| {
            let name = files.icc_profile.clone().expect("a profile");
            let mut state = shelf.state.lock().unwrap();
            state.begun.push(name.clone());
            shelf.changed.notify_all();
            // The third begins once the check took the first.
            let early = |state: &mut Shelved| match &*name {
                "0" => false,
                "8" => !state.begun.contains(&"12".into()),
                _ => !state.let_go.contains("8"),
            };
            let mut state = shelf.changed.wait_while(state, early).unwrap();
            clock.set(after(1000 * name.parse::<u64>().expect("seconds")));
            state.let_go.insert(name);
            shelf.changed.notify_all();
            Ok(None)
        }
    };
    let all = ["0", "8", "12"].map(profile);

    let patience = Duration::from_secs(5);
    let problems = check_with(read, Path::new("/"), &all, patience, &clock);

    assert_eq!(told(problems), [None, late("/8", 5), late("/12", 5)]);
}
