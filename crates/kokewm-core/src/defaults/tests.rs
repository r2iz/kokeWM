// SPDX-License-Identifier: GPL-3.0-or-later
//! L1 (tempdir): copying the defaults' modules into a user's directory, and the record of
//! what was copied (m3-plan K2).

use std::fs;
use std::os::unix::fs::{FileTypeExt as _, PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};

use rustix::fs::{FileType, Mode, mknodat};
use sha2::{Digest as _, Sha256};
use tempfile::TempDir;

use super::{DefaultsError, Manifest, Outcome, Skel, copy, copy_in, materialize};

const PACKAGE: &str = "9.8.7";
const CONFIG: &str = "config.toml";
const POLICY: &str = "policy";

/// A skel, a user's configuration directory (not made yet) and a state directory's
/// `defaults/` (not made yet), in one temporary directory.
struct Fixture {
    tmp: TempDir,
}

impl Fixture {
    /// A skel with `config.toml` and `policy/` (`Default.cs` and `sub/Helper.cs`).
    fn new() -> Self {
        let tmp = tempfile::tempdir().expect("a directory");
        let skel = tmp.path().join("skel");
        fs::create_dir_all(skel.join("policy/sub")).expect("the skel");
        fs::write(skel.join("skel.toml"), "sdk_api = 3\n").expect("skel.toml");
        fs::write(skel.join(CONFIG), "#[power]\n#dpms_timeout = 2700\n").expect("config.toml");
        fs::write(skel.join("policy/Default.cs"), "class Default {}\n").expect("Default.cs");
        fs::write(skel.join("policy/sub/Helper.cs"), "class Helper {}\n").expect("Helper.cs");
        Self { tmp }
    }

    fn skel_dir(&self) -> PathBuf {
        self.tmp.path().join("skel")
    }

    fn skel(&self) -> Skel {
        Skel::open(&self.skel_dir(), PACKAGE).expect("the skel")
    }

    /// The user's configuration directory.
    fn config(&self) -> PathBuf {
        self.tmp.path().join("home/.config/kokewm")
    }

    /// The record's directory, `$XDG_STATE_HOME/kokewm/defaults`.
    fn record(&self) -> PathBuf {
        self.tmp.path().join("home/.local/state/kokewm/defaults")
    }

    fn manifest(&self) -> Manifest {
        Manifest::open(&self.record()).expect("the record")
    }

    fn copy(&self, module: &str, manifest: &mut Manifest) -> Result<Outcome, DefaultsError> {
        materialize(&self.skel(), &self.config(), module, manifest)
    }
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The names in `dir`, sorted (none if it does not exist).
fn names(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .map(|e| {
            e.expect("an entry")
                .file_name()
                .into_string()
                .expect("UTF-8")
        })
        .collect();
    names.sort();
    names
}

/// `manifest.toml` of the record, as TOML.
fn recorded(f: &Fixture) -> toml::Table {
    fs::read_to_string(f.record().join("manifest.toml"))
        .expect("manifest.toml")
        .parse()
        .expect("TOML")
}

#[test]
fn a_file_module_is_copied_into_a_new_directory_and_recorded() {
    let f = Fixture::new();
    let mut manifest = f.manifest();

    let outcome = f.copy(CONFIG, &mut manifest).expect("a copy");

    assert_eq!(outcome, Outcome::Copied);
    let original = fs::read(f.skel_dir().join(CONFIG)).expect("the original");
    assert_eq!(
        fs::read(f.config().join(CONFIG)).expect("the copy"),
        original
    );
    assert_eq!(names(&f.config()), [CONFIG], "nothing else is left");
    assert!(manifest.copied(CONFIG));
    let table = recorded(&f);
    assert_eq!(table["format"].as_integer(), Some(1));
    let module = &table["module"][CONFIG];
    assert_eq!(module["package"].as_str(), Some(PACKAGE));
    assert_eq!(module["sdk_api"].as_integer(), Some(3));
    assert_eq!(
        module["files"][CONFIG].as_str(),
        Some(sha256(&original).as_str())
    );
    assert_eq!(
        fs::read(f.record().join("pristine").join(CONFIG)).expect("the pristine copy"),
        original
    );
    drop(manifest);
    assert!(
        Manifest::open(&f.record())
            .expect("the record again")
            .copied(CONFIG),
        "the record is kept"
    );
}

#[test]
fn a_directory_module_is_copied_whole() {
    let f = Fixture::new();
    let mut manifest = f.manifest();

    assert_eq!(
        f.copy(POLICY, &mut manifest).expect("a copy"),
        Outcome::Copied
    );

    for file in ["policy/Default.cs", "policy/sub/Helper.cs"] {
        let original = fs::read(f.skel_dir().join(file)).expect("the original");
        assert_eq!(fs::read(f.config().join(file)).expect(file), original);
        assert_eq!(
            fs::read(f.record().join("pristine").join(file)).expect(file),
            original
        );
        assert_eq!(
            recorded(&f)["module"][POLICY]["files"][file].as_str(),
            Some(sha256(&original).as_str()),
            "{file}"
        );
    }
    assert_eq!(names(&f.config()), [POLICY]);
    assert!(!manifest.copied(CONFIG));
}

#[test]
fn what_is_there_is_left_alone() {
    let f = Fixture::new();
    fs::create_dir_all(f.config().join(POLICY)).expect("the user's policy");
    fs::write(f.config().join(CONFIG), "# mine\n").expect("the user's config");
    let mut manifest = f.manifest();

    for module in [CONFIG, POLICY] {
        assert_eq!(
            f.copy(module, &mut manifest).expect(module),
            Outcome::Present
        );
    }

    assert_eq!(
        fs::read_to_string(f.config().join(CONFIG)).expect("config"),
        "# mine\n"
    );
    assert!(names(&f.config().join(POLICY)).is_empty());
    assert!(!manifest.copied(CONFIG) && !manifest.copied(POLICY));
    assert_eq!(names(&f.record()), [".lock"], "nothing is recorded");
}

/// A link in the module's place is there, wherever it leads (or not): kokeWM neither
/// writes through it nor replaces it.
#[test]
fn a_link_in_the_place_of_a_module_is_left_alone() {
    let f = Fixture::new();
    fs::create_dir_all(f.config()).expect("the directory");
    let elsewhere = f.tmp.path().join("dotfiles");
    fs::create_dir(&elsewhere).expect("elsewhere");
    symlink(elsewhere.join("config.toml"), f.config().join(CONFIG)).expect("a dangling link");
    symlink(elsewhere.join("policy"), f.config().join(POLICY)).expect("a dangling link");
    let mut manifest = f.manifest();

    for module in [CONFIG, POLICY] {
        assert_eq!(
            f.copy(module, &mut manifest).expect(module),
            Outcome::Present
        );
    }

    assert!(
        names(&elsewhere).is_empty(),
        "nothing is written through a link"
    );
    assert!(
        fs::symlink_metadata(f.config().join(CONFIG))
            .expect("the link")
            .is_symlink()
    );
}

/// The configuration directory may itself be a link (into the user's dotfiles, say): the
/// module goes where it leads.
#[test]
fn a_linked_configuration_directory_is_followed() {
    let f = Fixture::new();
    let dotfiles = f.tmp.path().join("dotfiles/kokewm");
    fs::create_dir_all(&dotfiles).expect("the dotfiles");
    fs::create_dir_all(f.config().parent().expect("a parent")).expect(".config");
    symlink(&dotfiles, f.config()).expect("the link");
    let mut manifest = f.manifest();

    assert_eq!(
        f.copy(CONFIG, &mut manifest).expect("a copy"),
        Outcome::Copied
    );

    assert!(dotfiles.join(CONFIG).is_file());
}

/// m3-plan 3 の 35: a module the user removed after it was copied stays removed.
#[test]
fn a_removed_module_is_not_copied_again() {
    let f = Fixture::new();
    let mut manifest = f.manifest();
    for module in [CONFIG, POLICY] {
        assert_eq!(
            f.copy(module, &mut manifest).expect(module),
            Outcome::Copied
        );
    }
    fs::remove_dir_all(f.config().join(POLICY)).expect("the user removes policy/");
    fs::remove_file(f.config().join(CONFIG)).expect("the user removes config.toml");

    for module in [CONFIG, POLICY] {
        assert_eq!(
            f.copy(module, &mut manifest).expect(module),
            Outcome::Declined
        );
    }
    drop(manifest);
    let mut again = f.manifest();
    for module in [CONFIG, POLICY] {
        assert_eq!(f.copy(module, &mut again).expect(module), Outcome::Declined);
    }

    assert!(names(&f.config()).is_empty());
}

/// Something of the module's name may appear between the check and the copy's placing
/// (another kokeWM, an editor): it stays, and the copy is dropped unrecorded.
#[test]
fn a_module_that_appears_meanwhile_wins() {
    let f = Fixture::new();
    fs::create_dir_all(f.config()).expect("the directory");
    for module in [CONFIG, POLICY] {
        let staged =
            copy::stage(&f.skel_dir().join(module), &f.config(), module).expect("a staged copy");
        fs::create_dir(f.config().join(module)).expect("the other's");

        assert!(!staged.place().expect("no error"), "{module}");

        assert!(names(&f.config().join(module)).is_empty(), "{module}");
    }
    assert_eq!(names(&f.config()), [CONFIG, POLICY], "no copy is left over");

    fs::remove_dir(f.config().join(CONFIG)).expect("cleared");
    fs::write(f.config().join(CONFIG), "# the other's\n").expect("the other's file");
    let mut manifest = f.manifest();
    assert_eq!(
        copy_in(&f.skel(), &f.config(), CONFIG, &mut manifest).expect("no error"),
        Outcome::Present
    );
    assert_eq!(
        fs::read_to_string(f.config().join(CONFIG)).expect("the other's"),
        "# the other's\n"
    );
    assert!(!manifest.copied(CONFIG));
    assert!(!f.record().join("manifest.toml").exists());
}

/// The record is saved through a temporary file beside it (Codex's D4-01): whatever is at
/// the names it might take (a link to a file elsewhere, a FIFO, a file a crashed kokeWM of the
/// same PID left) is neither written through, opened, nor removed.
#[test]
fn the_record_is_saved_without_touching_what_is_at_its_temporary_names() {
    let f = Fixture::new();
    fs::create_dir_all(f.record()).expect("the record's directory");
    let outside = f.tmp.path().join("outside");
    fs::write(&outside, "the user's\n").expect("a file elsewhere");
    let pid = std::process::id();
    let linked = [
        f.record().join(format!(".manifest.toml.{pid}")),
        f.record().join(format!(".manifest.toml.{pid}-1")),
    ];
    for link in &linked {
        fs::hard_link(&outside, link).expect("a hard link");
    }
    let fifo = f.record().join(format!(".manifest.toml.{pid}-0"));
    mknodat(
        rustix::fs::CWD,
        &fifo,
        FileType::Fifo,
        Mode::from_raw_mode(0o644),
        0,
    )
    .expect("a FIFO");
    let (done, copied) = std::sync::mpsc::channel();
    let record = f.record();
    std::thread::spawn(move || {
        let mut manifest = f.manifest();
        let outcome = f.copy(CONFIG, &mut manifest).map_err(|e| e.to_string());
        let _ = done.send((outcome, f));
    });

    let (outcome, f) = copied
        .recv_timeout(std::time::Duration::from_secs(20))
        .expect("the save does not block");

    assert_eq!(outcome, Ok(Outcome::Copied));
    assert_eq!(
        fs::read_to_string(&outside).expect("the file elsewhere"),
        "the user's\n"
    );
    for link in &linked {
        assert_eq!(
            fs::read_to_string(link).expect("still there"),
            "the user's\n"
        );
    }
    assert!(
        fifo.symlink_metadata()
            .expect("still there")
            .file_type()
            .is_fifo()
    );
    assert!(recorded(&f)["module"].get(CONFIG).is_some());
    let left: Vec<String> = names(&record)
        .into_iter()
        .filter(|n| n.starts_with(".manifest.toml."))
        .collect();
    assert_eq!(left.len(), 3, "only what was there: {left:?}");
}

/// The pristine copy is the copy that was placed, file for file (Codex's D4-02): it is made
/// from the staged copy, not from a second read of the original, which may have changed
/// meanwhile (a package update).
#[test]
fn the_pristine_copy_is_the_staged_copy_even_when_the_original_changes() {
    let f = Fixture::new();
    fs::create_dir_all(f.config()).expect("the directory");
    let manifest = f.manifest();
    let staged =
        copy::stage(&f.skel_dir().join(POLICY), &f.config(), POLICY).expect("a staged copy");
    fs::write(f.skel_dir().join("policy/Default.cs"), "class Updated {}\n").expect("updated");

    manifest.keep_pristine(POLICY, &staged).expect("kept");

    let files = staged.files().clone();
    assert_eq!(files.len(), 2);
    for (path, sha) in &files {
        let pristine = fs::read(f.record().join("pristine").join(path)).expect(path);
        assert_eq!(&sha256(&pristine), sha, "{path}");
    }
}

#[test]
fn a_read_only_destination_fails_and_leaves_nothing() {
    let f = Fixture::new();
    fs::create_dir_all(f.config()).expect("the directory");
    fs::set_permissions(f.config(), fs::Permissions::from_mode(0o555)).expect("read-only");
    let mut manifest = f.manifest();

    let result = f.copy(POLICY, &mut manifest);

    fs::set_permissions(f.config(), fs::Permissions::from_mode(0o755)).expect("writable");
    assert!(
        matches!(result, Err(DefaultsError::Io { .. })),
        "{result:?}"
    );
    assert!(names(&f.config()).is_empty());
    assert!(!manifest.copied(POLICY));
    assert!(!f.record().join("manifest.toml").exists());
}

/// A copy that cannot be recorded is not made: it would be copied again once removed. (A
/// record whose lock cannot be made is not opened: H5, D4-02.)
#[test]
fn a_read_only_record_fails_and_copies_nothing() {
    let f = Fixture::new();
    fs::create_dir_all(f.record()).expect("the record's directory");
    fs::set_permissions(f.record(), fs::Permissions::from_mode(0o555)).expect("read-only");

    let result = Manifest::open(&f.record()).and_then(|mut manifest| {
        let copied = f.copy(CONFIG, &mut manifest);
        assert!(!manifest.copied(CONFIG));
        copied
    });

    fs::set_permissions(f.record(), fs::Permissions::from_mode(0o755)).expect("writable");
    assert!(
        matches!(result, Err(DefaultsError::Io { .. })),
        "{result:?}"
    );
    assert!(names(&f.config()).is_empty());
}

/// H5 (CP-M3-1a's D4-02): two kokeWMs of one state directory copy one after the other. The
/// record is locked while it is open, and read once the lock is taken: a second record waits
/// for the first to be let go, and reads what it recorded, so that its save does not lose it.
#[test]
fn a_second_record_waits_for_the_first_and_reads_its_copy() {
    let f = Fixture::new();
    let mut first = f.manifest();
    assert_eq!(f.copy(CONFIG, &mut first).expect("copied"), Outcome::Copied);

    let record = f.record();
    let (opened, waited) = std::sync::mpsc::channel();
    let second = std::thread::spawn(move || {
        let manifest = Manifest::open(&record);
        opened.send(()).expect("the test waits");
        manifest.map(|m| m.copied(CONFIG))
    });
    let waits = waited
        .recv_timeout(std::time::Duration::from_millis(300))
        .is_err();
    drop(first);

    assert!(waits, "the second record did not wait for the first");
    assert!(
        second.join().expect("the thread").expect("the record"),
        "the second record does not know the first's copy"
    );
}

/// The defaults hold regular files and directories only: a FIFO (which would block the
/// copy), a socket, a device or a link in a module fails it, whole.
#[test]
fn a_module_with_other_than_files_and_directories_is_refused() {
    let f = Fixture::new();
    let skel = f.skel_dir();
    mknodat(
        rustix::fs::CWD,
        skel.join("policy/sub/fifo"),
        FileType::Fifo,
        Mode::from_raw_mode(0o644),
        0,
    )
    .expect("a FIFO");
    let mut manifest = f.manifest();

    let result = f.copy(POLICY, &mut manifest);

    assert!(
        matches!(&result, Err(DefaultsError::Unsupported { path }) if path.ends_with("fifo")),
        "{result:?}"
    );
    assert!(names(&f.config()).is_empty(), "nothing is placed or left");
    assert!(!manifest.copied(POLICY));

    fs::remove_file(skel.join(CONFIG)).expect("config.toml");
    symlink("policy/Default.cs", skel.join(CONFIG)).expect("a link");
    let result = f.copy(CONFIG, &mut manifest);
    assert!(
        matches!(&result, Err(DefaultsError::Unsupported { .. })),
        "{result:?}"
    );
    assert!(names(&f.config()).is_empty());
}

/// A FIFO in the module's place is there: it is never opened (which would block).
#[test]
fn a_fifo_in_the_place_of_a_module_is_left_alone() {
    let f = Fixture::new();
    fs::create_dir_all(f.config()).expect("the directory");
    mknodat(
        rustix::fs::CWD,
        f.config().join(CONFIG),
        FileType::Fifo,
        Mode::from_raw_mode(0o644),
        0,
    )
    .expect("a FIFO");
    let mut manifest = f.manifest();

    assert_eq!(
        f.copy(CONFIG, &mut manifest).expect("no error"),
        Outcome::Present
    );
}

/// The defaults are read-only where they are installed; the user's copy is the user's to
/// change.
#[test]
fn the_copy_of_a_read_only_original_can_be_changed() {
    let f = Fixture::new();
    let original = f.skel_dir().join("policy/Default.cs");
    fs::set_permissions(&original, fs::Permissions::from_mode(0o444)).expect("read-only");
    let mut manifest = f.manifest();

    assert_eq!(
        f.copy(POLICY, &mut manifest).expect("a copy"),
        Outcome::Copied
    );

    let copied = fs::metadata(f.config().join("policy/Default.cs")).expect("the copy");
    assert_ne!(
        copied.permissions().mode() & 0o200,
        0,
        "writable by its owner"
    );
}

#[test]
fn a_module_is_one_name_of_the_skel() {
    let f = Fixture::new();
    let mut manifest = f.manifest();
    for module in ["", ".", "..", "policy/sub", "/etc", "skel.toml"] {
        let result = f.copy(module, &mut manifest);
        assert!(
            matches!(&result, Err(DefaultsError::Module { .. })),
            "{module:?}: {result:?}"
        );
    }
    let result = f.copy("absent", &mut manifest);
    assert!(
        matches!(&result, Err(DefaultsError::Io { .. })),
        "{result:?}"
    );
    assert!(names(&f.config()).is_empty());
}

#[test]
fn a_record_that_cannot_be_read_is_an_error() {
    let f = Fixture::new();
    fs::create_dir_all(f.record()).expect("the record's directory");
    for text in ["format = 1\nmodule = 3\n", "not toml", "format = 2\n"] {
        fs::write(f.record().join("manifest.toml"), text).expect("manifest.toml");
        let result = Manifest::open(&f.record());
        assert!(
            matches!(&result, Err(DefaultsError::Invalid { .. })),
            "{text:?}: {:?}",
            result.map(|_| ())
        );
    }
    fs::remove_file(f.record().join("manifest.toml")).expect("removed");
    mknodat(
        rustix::fs::CWD,
        f.record().join("manifest.toml"),
        FileType::Fifo,
        Mode::from_raw_mode(0o644),
        0,
    )
    .expect("a FIFO");
    assert!(Manifest::open(&f.record()).is_err(), "a FIFO is not read");
}

#[test]
fn a_skel_says_its_sdk_api() {
    let f = Fixture::new();
    assert_eq!(f.skel().sdk_api(), 3);
    for text in ["", "sdk_api = \"3\"\n", "sdk_api = 3\nother = 1\n"] {
        fs::write(f.skel_dir().join("skel.toml"), text).expect("skel.toml");
        let result = Skel::open(&f.skel_dir(), PACKAGE);
        assert!(
            matches!(&result, Err(DefaultsError::Invalid { .. })),
            "{text:?}"
        );
    }
    fs::remove_file(f.skel_dir().join("skel.toml")).expect("removed");
    assert!(matches!(
        Skel::open(&f.skel_dir(), PACKAGE),
        Err(DefaultsError::Io { .. })
    ));
}
