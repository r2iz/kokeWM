// SPDX-License-Identifier: GPL-3.0-or-later
//! The defaults an installed kokeWM copies into the user's directories (m3-plan 3 の 34–39,
//! 4.6): a module of the read-only skel (one file or one directory) is copied whole, only
//! when nothing of its name is there and it was never copied before, and the record keeps
//! what was copied (its origin, the sha256 of each file, and a pristine copy).

mod copy;
mod record;
#[cfg(test)]
mod tests;

use std::io;
use std::path::{Component, Path, PathBuf};

use serde::Deserialize;

pub(crate) use record::Manifest;

/// The skel's description of itself, beside its modules.
const SKEL_FILE: &str = "skel.toml";

/// Why a default was not copied, or its record not read.
#[derive(Debug, thiserror::Error)]
pub(crate) enum DefaultsError {
    /// Not the name of one entry of the skel.
    #[error("{module:?} is not the name of a default")]
    Module { module: String },
    #[error("{}: {source}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    /// The skel holds something else than regular files and directories (a FIFO, a link).
    #[error("{}: only regular files and directories are copied", path.display())]
    Unsupported { path: PathBuf },
    /// `skel.toml` or the record's `manifest.toml` cannot be used.
    #[error("{}: {message}", path.display())]
    Invalid { path: PathBuf, message: String },
}

/// What [`materialize`] did with a module.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// It was copied, and recorded.
    Copied,
    /// Something of its name is there (whatever it is): nothing was copied.
    Present,
    /// It was copied once and has been removed since: the user's choice, which stays.
    Declined,
}

/// The tree of defaults an installed kokeWM copies from (`<data>/skel`), and what it is.
#[derive(Clone, Debug)]
pub(crate) struct Skel {
    dir: PathBuf,
    origin: Origin,
}

/// Where a copy came from: the package's version, and the version of the policy SDK's
/// public API that the skel's policy is written against (`skel.toml`'s `sdk_api`).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Origin {
    package: String,
    sdk_api: u32,
}

/// `skel.toml`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SkelFile {
    sdk_api: u32,
}

impl Skel {
    /// The skel in `dir`, of the package of version `package`: its `skel.toml` must say
    /// its `sdk_api`.
    pub(crate) fn open(dir: &Path, package: &str) -> Result<Self, DefaultsError> {
        let path = dir.join(SKEL_FILE);
        let text = record::read_small_text(&path).map_err(|e| io_error(&path, e))?;
        let file: SkelFile = toml::from_str(&text).map_err(|e| DefaultsError::Invalid {
            path: path.clone(),
            message: e.message().to_owned(),
        })?;
        Ok(Self {
            dir: dir.to_owned(),
            origin: Origin {
                package: package.to_owned(),
                sdk_api: file.sdk_api,
            },
        })
    }

    /// The version of the SDK's public API its policy is written against.
    pub(crate) fn sdk_api(&self) -> u32 {
        self.origin.sdk_api
    }
}

/// Copies the module `module` of `skel` (the name of a file or a directory in it) into the
/// directory `dst` (made if needed), unless something of its name is there in any form,
/// a link or a FIFO too ([`Outcome::Present`]), or `manifest` says it was copied before
/// ([`Outcome::Declined`]). A copy is made whole beside its place and put there at once; it
/// is recorded in `manifest`, with a pristine copy, before it counts as [`Outcome::Copied`]:
/// a copy that cannot be recorded is not made. Errors leave nothing in `dst`, but when
/// saving the record fails after the copy was put in place (it then stays, unrecorded).
pub(crate) fn materialize(
    skel: &Skel,
    dst: &Path,
    module: &str,
    manifest: &mut Manifest,
) -> Result<Outcome, DefaultsError> {
    if !is_module_name(module) {
        return Err(DefaultsError::Module {
            module: module.to_owned(),
        });
    }
    let place = dst.join(module);
    match place.symlink_metadata() {
        Ok(_) => return Ok(Outcome::Present),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(io_error(&place, e)),
    }
    if manifest.copied(module) {
        return Ok(Outcome::Declined);
    }
    copy_in(skel, dst, module, manifest)
}

/// The copy of [`materialize`] once nothing was found in the module's place: something may
/// still appear there before the copy is put in place, and then stays.
fn copy_in(
    skel: &Skel,
    dst: &Path,
    module: &str,
    manifest: &mut Manifest,
) -> Result<Outcome, DefaultsError> {
    let src = skel.dir.join(module);
    src.symlink_metadata().map_err(|e| io_error(&src, e))?;
    std::fs::create_dir_all(dst).map_err(|e| io_error(dst, e))?;
    let staged = copy::stage(&src, dst, module)?;
    manifest.keep_pristine(module, &staged)?;
    let files = staged.files().clone();
    if !staged.place()? {
        return Ok(Outcome::Present);
    }
    manifest.record(module, &skel.origin, &files)?;
    Ok(Outcome::Copied)
}

/// Whether `module` names one entry of the skel, not the skel's own `skel.toml`.
fn is_module_name(module: &str) -> bool {
    let mut components = Path::new(module).components();
    matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(name)), None) if name == module && module != SKEL_FILE
    )
}

fn io_error(path: &Path, source: io::Error) -> DefaultsError {
    DefaultsError::Io {
        path: path.to_owned(),
        source,
    }
}
