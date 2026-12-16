// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the checking children find SPIRV-Tools (J-7223 as choice (d) settled it): kokeWM
//! resolves `spirv-opt` and `spirv-val` once, when its checker starts, in the absolute
//! directories of the `PATH` it was started with (an empty or relative entry would search
//! kokeWM's working directory: it is passed over), and hands each child the two absolute
//! paths in its environment. A tool not found then refuses every shader as `NO_TOOLS` for
//! the session, without a child.

use std::ffi::{CString, OsStr};
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

/// The child's variable that holds `spirv-opt`'s absolute path.
pub(crate) const OPTIMIZER_ENV: &str = "KOKEWM_SPIRV_OPT";
/// The child's variable that holds `spirv-val`'s absolute path.
pub(crate) const VALIDATOR_ENV: &str = "KOKEWM_SPIRV_VAL";

/// The two tools, by absolute path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ToolPaths {
    pub(crate) optimizer: PathBuf,
    pub(crate) validator: PathBuf,
}

impl ToolPaths {
    /// The first `spirv-opt` and `spirv-val` that are executable files in the absolute
    /// directories of `path`, in its order; `None` if either is missing.
    pub(crate) fn find(path: &OsStr) -> Option<Self> {
        Some(Self {
            optimizer: find_in(path, "spirv-opt")?,
            validator: find_in(path, "spirv-val")?,
        })
    }

    /// The child's environment: the two variables, nothing else.
    pub(crate) fn env(&self) -> Vec<CString> {
        [
            (OPTIMIZER_ENV, &self.optimizer),
            (VALIDATOR_ENV, &self.validator),
        ]
        .into_iter()
        .filter_map(|(name, at)| {
            CString::new([name.as_bytes(), b"=", at.as_os_str().as_bytes()].concat()).ok()
        })
        .collect()
    }
}

fn find_in(path: &OsStr, name: &str) -> Option<PathBuf> {
    std::env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|candidate| is_executable(candidate))
}

fn is_executable(at: &Path) -> bool {
    std::fs::metadata(at).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::os::unix::fs::PermissionsExt as _;

    use super::ToolPaths;

    fn tool(dir: &std::path::Path, name: &str, mode: u32) {
        let at = dir.join(name);
        std::fs::write(&at, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn the_tools_are_found_by_absolute_path_in_the_paths_order() {
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        tool(a.path(), "spirv-opt", 0o755);
        tool(b.path(), "spirv-opt", 0o755);
        tool(b.path(), "spirv-val", 0o755);
        let path = std::env::join_paths([a.path(), b.path()]).unwrap();
        let found = ToolPaths::find(&path).expect("both");
        assert_eq!(found.optimizer, a.path().join("spirv-opt"));
        assert_eq!(found.validator, b.path().join("spirv-val"));
        let env = found.env();
        assert_eq!(env.len(), 2);
        assert!(env[0].to_str().unwrap().starts_with("KOKEWM_SPIRV_OPT=/"));
    }

    #[test]
    fn relative_and_empty_entries_and_files_not_executable_are_passed_over() {
        let dir = tempfile::tempdir().unwrap();
        tool(dir.path(), "spirv-opt", 0o644);
        tool(dir.path(), "spirv-val", 0o755);
        let mut path = OsString::from(":.:relative/bin:");
        path.push(dir.path());
        assert_eq!(ToolPaths::find(&path), None, "spirv-opt is not executable");
        assert_eq!(ToolPaths::find(&OsString::from(":.:")), None);
    }
}
