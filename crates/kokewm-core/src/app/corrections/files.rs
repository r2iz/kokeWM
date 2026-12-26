// SPDX-License-Identifier: GPL-3.0-or-later
//! The files that correct an output's colors, as `outputs.toml` names them, and the LUT they
//! make together.

use std::fs::OpenOptions;
use std::io::{self, Read as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use koke_color::Lut3;
use koke_correction::{BakeError, Correction, CubeError, CubeLut, IccError, IccProfile};

/// The most a profile may have: monitors' have a few KB to a few MB.
const MAX_PROFILE_BYTES: u64 = 16 << 20;
/// The most a `.cube` file may have: 129 nodes an axis have some 60 MB.
const MAX_CUBE_BYTES: u64 = 64 << 20;

/// The files of one output's correction, as the user wrote them: paths, from the configuration
/// directory if they are relative.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct CorrectionFiles {
    /// The 3D LUT of the look the user wants, a `.cube` file.
    pub(crate) lut: Option<String>,
    /// The monitor's ICC profile.
    pub(crate) icc_profile: Option<String>,
}

/// Why an output's colors are not corrected.
#[derive(Debug, thiserror::Error)]
pub(crate) enum CorrectionError {
    #[error("{}: {source}", .path.display())]
    Read { path: PathBuf, source: io::Error },
    #[error("{}: not a regular file", .0.display())]
    NotAFile(PathBuf),
    #[error("{}: more than {} MiB", .path.display(), .most >> 20)]
    TooLarge { path: PathBuf, most: u64 },
    #[error("{}: {problem}", .path.display())]
    Look { path: PathBuf, problem: CubeError },
    #[error("{}: {problem}", .path.display())]
    Profile { path: PathBuf, problem: IccError },
    #[error("{}: {problem}", .files)]
    Bake { files: String, problem: BakeError },
    /// Reading them panicked, or there was no thread to do it.
    #[error("the files could not be read (a fault of kokeWM's)")]
    Fault,
    /// They may be on a dead network mount.
    #[error("{files}: not read within {} s", .patience.as_secs())]
    Late { files: String, patience: Duration },
}

impl CorrectionFiles {
    /// Whether they correct nothing.
    pub(crate) fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Reads the files, from `dir` where their paths are relative, and makes their LUT:
    /// `None` if it would change no color. Takes as long as the disk and the tables do.
    pub(crate) fn load(&self, dir: &Path) -> Result<Option<Lut3>, CorrectionError> {
        let look = self.lut.as_ref().map(|name| {
            let path = dir.join(name);
            let bytes = read(&path, MAX_CUBE_BYTES)?;
            CubeLut::parse(&bytes).map_err(|problem| CorrectionError::Look { path, problem })
        });
        let profile = self.icc_profile.as_ref().map(|name| {
            let path = dir.join(name);
            let bytes = read(&path, MAX_PROFILE_BYTES)?;
            IccProfile::parse(&bytes).map_err(|problem| CorrectionError::Profile { path, problem })
        });
        let correction = Correction {
            look: look.transpose()?,
            profile: profile.transpose()?,
        };
        correction.bake().map_err(|problem| CorrectionError::Bake {
            files: self.names(dir),
            problem,
        })
    }

    /// The files' paths, for a message.
    pub(super) fn names(&self, dir: &Path) -> String {
        let names = [&self.lut, &self.icc_profile].into_iter().flatten();
        let names: Vec<String> = names
            .map(|name| dir.join(name).display().to_string())
            .collect();
        names.join(" with ")
    }
}

/// The regular file at `path`, of at most `most` bytes. A FIFO or a device is not waited for.
fn read(path: &Path, most: u64) -> Result<Vec<u8>, CorrectionError> {
    let failed = |source| CorrectionError::Read {
        path: path.to_owned(),
        source,
    };
    #[expect(clippy::cast_possible_wrap, reason = "open(2)'s flags are an int")]
    let flags = rustix::fs::OFlags::NONBLOCK.bits() as i32;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(flags)
        .open(path)
        .map_err(failed)?;
    let too_large = || CorrectionError::TooLarge {
        path: path.to_owned(),
        most,
    };
    let facts = file.metadata().map_err(failed)?;
    if !facts.is_file() {
        return Err(CorrectionError::NotAFile(path.to_owned()));
    }
    if facts.len() > most {
        return Err(too_large());
    }
    // It may have grown since.
    let mut bytes = Vec::new();
    file.take(most + 1)
        .read_to_end(&mut bytes)
        .map_err(failed)?;
    if bytes.len() as u64 > most {
        return Err(too_large());
    }
    Ok(bytes)
}
