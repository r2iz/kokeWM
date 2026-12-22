// SPDX-License-Identifier: GPL-3.0-or-later
//! Why a handle ended with its grants, kept beside where its socket was: the commands that come
//! after can then tell it, though the process that held the handle is gone.

use std::fs;
use std::time::Duration;

use super::private_dir::PrivateDir;

/// How long they are kept at least. They go when another handle is made.
const KEPT: Duration = Duration::from_secs(60 * 60);
const EXTENSION: &str = "ended";

/// Leaves `words` for `handle`. Without them its commands only know that it is not open.
pub(crate) fn leave(dir: &PrivateDir, handle: &str, words: &str) {
    let _ = fs::write(dir.entry(&file_name(handle)), words);
}

pub(crate) fn of(dir: &PrivateDir, handle: &str) -> Option<String> {
    fs::read_to_string(dir.entry(&file_name(handle)))
        .ok()
        .filter(|words| !words.is_empty())
}

pub(crate) fn forget_old(dir: &PrivateDir) {
    let old = |file: &fs::DirEntry| {
        let left = file.metadata().and_then(|found| found.modified()).ok();
        file.path().extension().is_some_and(|e| e == EXTENSION)
            && left.and_then(|at| at.elapsed().ok()) > Some(KEPT)
    };
    for file in fs::read_dir(dir.entry("")).into_iter().flatten().flatten() {
        if old(&file) {
            let _ = fs::remove_file(file.path());
        }
    }
}

fn file_name(handle: &str) -> String {
    format!("{handle}.{EXTENSION}")
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::time::SystemTime;

    use super::{PrivateDir, forget_old, leave, of};

    #[test]
    fn only_old_last_words_are_forgotten() {
        let base = tempfile::tempdir().unwrap();
        let path = base.path().join("agents");
        let dir = PrivateDir::create(&path).unwrap();
        leave(&dir, "a", "why a");
        leave(&dir, "b", "why b");
        File::create(path.join("c.sock")).unwrap();
        for name in ["a.ended", "c.sock"] {
            let file = File::options().write(true).open(path.join(name)).unwrap();
            file.set_modified(SystemTime::UNIX_EPOCH).unwrap();
        }
        forget_old(&dir);
        assert_eq!(of(&dir, "a"), None);
        assert_eq!(of(&dir, "b").as_deref(), Some("why b"));
        assert!(path.join("c.sock").exists());
    }
}
