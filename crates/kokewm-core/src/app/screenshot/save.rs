// SPDX-License-Identifier: GPL-3.0-or-later
//! Where screenshots are written, and writing one (m3-plan 3 の 46, P6a; ADR-024): the
//! user's pictures directory (`XDG_PICTURES_DIR` of xdg-user-dirs), else HOME, as GNOME
//! Shell writes a bare file name; each screenshot a new PNG file `NAME.png`, else
//! `NAME-1.png`, `NAME-2.png`, …, created with `O_CREAT | O_EXCL | O_NOFOLLOW`: an existing
//! file, or a symlink in its place, is never written through or replaced. A picture can also
//! be written into a file its caller made ([`encode_into`]: a window shot's, judgment-log
//! 149); the caller removes the file if the write fails.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

use koke_dbus::mutter::ShotName;

use super::compose::Picture;

/// How many names a screenshot tries before it gives up (`NAME.png` and `NAME-1.png` up to
/// this).
const MAX_NUMBER: u32 = 10_000;

/// A screenshot could not be written.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SaveError {
    /// Neither the pictures directory nor HOME is known.
    #[error("no directory to write screenshots in (HOME is not set)")]
    NoDirectory,
    /// Every name up to `NAME-MAX_NUMBER.png` is taken.
    #[error("every name of {0:?} is taken")]
    NamesTaken(String),
    /// The file could not be created or written.
    #[error("cannot write {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    /// The PNG could not be encoded.
    #[error("cannot encode the PNG: {0}")]
    Encode(#[from] png::EncodingError),
    /// The encoded file could not be flushed to its disk.
    #[error("cannot flush the PNG to its disk: {0}")]
    Sync(#[source] io::Error),
}

/// The directory screenshots are written in, from the environment `env`: the existing
/// directory `XDG_PICTURES_DIR` of `$XDG_CONFIG_HOME/user-dirs.dirs` (else
/// `$HOME/.config/user-dirs.dirs`), else HOME.
pub(crate) fn shots_dir(env: impl Fn(&str) -> Option<OsString>) -> Result<PathBuf, SaveError> {
    let absolute = |name: &str| env(name).map(PathBuf::from).filter(|p| p.is_absolute());
    let home = absolute("HOME").ok_or(SaveError::NoDirectory)?;
    let config = absolute("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
    let pictures = std::fs::read_to_string(config.join("user-dirs.dirs"))
        .ok()
        .and_then(|text| pictures_dir(&text, &home))
        .filter(|dir| dir.is_dir());
    Ok(pictures.unwrap_or(home))
}

/// The pictures directory a `user-dirs.dirs` of `text` names, for the home `home`: an
/// absolute path, or one under `$HOME/` (xdg-user-dirs' two forms, quoted).
fn pictures_dir(text: &str, home: &Path) -> Option<PathBuf> {
    let value = text
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("XDG_PICTURES_DIR="))
        .next_back()?;
    let path = value.trim_end().strip_prefix('"')?.strip_suffix('"')?;
    match path.strip_prefix("$HOME") {
        Some("") => Some(home.to_owned()),
        Some(rest) => rest.strip_prefix('/').map(|rest| home.join(rest)),
        None => Some(PathBuf::from(path)).filter(|p| p.is_absolute()),
    }
}

/// Writes `picture` as a PNG into a new file of `name` in `dir`, never over an existing
/// file: the path it wrote. A file it could not finish is removed.
pub(crate) fn write_new(
    dir: &Path,
    name: &ShotName,
    picture: &Picture,
) -> Result<PathBuf, SaveError> {
    let stem = name.stem();
    for n in 0..=MAX_NUMBER {
        let path = if n == 0 {
            dir.join(format!("{stem}.png"))
        } else {
            dir.join(format!("{stem}-{n}.png"))
        };
        let file = match create_new(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(source) => return Err(SaveError::Io { path, source }),
        };
        if let Err(e) = encode_into(file, picture) {
            let _ = std::fs::remove_file(&path);
            return Err(match e {
                SaveError::Sync(source) => SaveError::Io { path, source },
                e => e,
            });
        }
        return Ok(path);
    }
    Err(SaveError::NamesTaken(stem.to_owned()))
}

/// Writes `picture` as a PNG into `file` (new and empty; the caller made it, and removes it
/// if this fails), then flushes it to its disk.
pub(crate) fn encode_into(file: File, picture: &Picture) -> Result<(), SaveError> {
    encode(picture, BufWriter::new(&file))?;
    file.sync_all().map_err(SaveError::Sync)
}

/// `picture` as a PNG of at most `most` bytes; none if it takes more.
pub(super) fn encode_within(picture: &Picture, most: usize) -> Result<Option<Vec<u8>>, SaveError> {
    let mut out = Within {
        bytes: Vec::new(),
        most,
        past: false,
    };
    match encode(picture, &mut out) {
        _ if out.past => Ok(None),
        Ok(()) => Ok(Some(out.bytes)),
        Err(e) => Err(e),
    }
}

/// Bytes kept in memory, refused past `most`.
struct Within {
    bytes: Vec<u8>,
    most: usize,
    past: bool,
}

impl Write for Within {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() > self.most - self.bytes.len() {
            self.past = true;
            return Err(io::Error::other("past the most bytes"));
        }
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A new file at `path` for the user only: `O_CREAT | O_EXCL | O_NOFOLLOW`, so that an
/// existing file or a symlink (dangling too) there is `AlreadyExists`.
fn create_new(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt as _;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
        .mode(0o600)
        .open(path)
}

/// Encodes `picture` as an 8-bit RGBA PNG into `out` (m6-plan 3 の 56: transparent where no
/// output is).
fn encode(picture: &Picture, mut out: impl Write) -> Result<(), SaveError> {
    let mut encoder = png::Encoder::new(&mut out, picture.width, picture.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&picture.rgba)?;
    writer.finish()?;
    out.flush().map_err(|e| SaveError::Encode(e.into()))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;

    fn picture() -> Picture {
        Picture {
            width: 3,
            height: 2,
            rgba: (0..24).collect(),
        }
    }

    fn decoded(path: &Path) -> (u32, u32, Vec<u8>) {
        let decoder = png::Decoder::new(io::BufReader::new(File::open(path).unwrap()));
        let mut reader = decoder.read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut buf).unwrap();
        assert_eq!(info.color_type, png::ColorType::Rgba);
        assert_eq!(info.bit_depth, png::BitDepth::Eight);
        buf.truncate(info.buffer_size());
        (info.width, info.height, buf)
    }

    fn name(text: &str) -> ShotName {
        ShotName::parse(text).unwrap()
    }

    /// m3-plan 3 の 46: `NAME.png`, then `NAME-1.png`, `NAME-2.png`: an existing file is
    /// never written over.
    #[test]
    fn each_screenshot_is_a_new_file() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("Screenshot-1.png"), b"kept").unwrap();
        let first = write_new(dir.path(), &name("Screenshot"), &picture()).unwrap();
        let second = write_new(dir.path(), &name("Screenshot.png"), &picture()).unwrap();
        let third = write_new(dir.path(), &name("Screenshot"), &picture()).unwrap();
        assert_eq!(first, dir.path().join("Screenshot.png"));
        assert_eq!(second, dir.path().join("Screenshot-2.png"));
        assert_eq!(third, dir.path().join("Screenshot-3.png"));
        assert_eq!(
            fs::read(dir.path().join("Screenshot-1.png")).unwrap(),
            b"kept"
        );
        assert_eq!(decoded(&first), (3, 2, (0..24).collect()));
        let mode = fs::metadata(&first).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "{mode:o}: the user's only");
    }

    /// m3-plan P6a: a symlink where the file would be is not followed (nor a dangling one,
    /// which O_CREAT alone would create a file through): the next name is taken.
    #[test]
    fn a_symlink_is_never_written_through() {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = dir.path().join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        let target = elsewhere.join("target");
        fs::write(&target, b"untouched").unwrap();
        symlink(&target, dir.path().join("Screenshot.png")).unwrap();
        symlink(
            elsewhere.join("dangling"),
            dir.path().join("Screenshot-1.png"),
        )
        .unwrap();
        let written = write_new(dir.path(), &name("Screenshot"), &picture()).unwrap();
        assert_eq!(written, dir.path().join("Screenshot-2.png"));
        assert_eq!(fs::read(&target).unwrap(), b"untouched");
        assert!(!elsewhere.join("dangling").exists());
    }

    /// Judgment-log 149 (the window shot's S1): the picture is encoded whole into the file
    /// its caller made (a window shot's file in its spool).
    #[test]
    fn a_picture_is_encoded_whole_into_the_file_it_is_given() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("given.png");
        let file = File::create(&path).unwrap();
        encode_into(file, &picture()).unwrap();
        assert_eq!(decoded(&path), (3, 2, (0..24).collect()));
    }

    #[test]
    fn a_picture_in_memory_is_the_files_or_none_past_its_most() {
        let whole = encode_within(&picture(), 1 << 20).unwrap().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("same.png");
        fs::write(&path, &whole).unwrap();
        assert_eq!(decoded(&path), (3, 2, (0..24).collect()));
        let exact = encode_within(&picture(), whole.len()).unwrap();
        assert_eq!(exact.as_ref(), Some(&whole));
        assert_eq!(encode_within(&picture(), whole.len() - 1).unwrap(), None);
    }

    #[test]
    fn a_directory_that_is_not_there_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("gone");
        assert!(matches!(
            write_new(&gone, &name("a"), &picture()),
            Err(SaveError::Io { .. })
        ));
    }

    fn env(vars: &[(&str, &Path)]) -> impl Fn(&str) -> Option<OsString> + use<> {
        let vars: HashMap<String, OsString> = vars
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.as_os_str().to_owned()))
            .collect();
        move |key| vars.get(key).cloned()
    }

    /// The pictures directory of `user-dirs.dirs` when it exists, under the configuration
    /// home the environment names (else HOME's `.config`); HOME otherwise.
    #[test]
    fn screenshots_go_to_the_pictures_directory_else_home() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let config = home.join("conf");
        fs::create_dir(&config).unwrap();
        assert_eq!(shots_dir(env(&[("HOME", home)])).unwrap(), home);

        fs::write(
            config.join("user-dirs.dirs"),
            "# written by xdg-user-dirs-update\nXDG_DESKTOP_DIR=\"$HOME/Desktop\"\n\
             XDG_PICTURES_DIR=\"$HOME/Bilder\"\n",
        )
        .unwrap();
        let with_config = env(&[("HOME", home), ("XDG_CONFIG_HOME", &config)]);
        assert_eq!(
            shots_dir(&with_config).unwrap(),
            home,
            "Bilder is not there"
        );
        fs::create_dir(home.join("Bilder")).unwrap();
        assert_eq!(shots_dir(&with_config).unwrap(), home.join("Bilder"));

        fs::create_dir(home.join(".config")).unwrap();
        fs::write(
            home.join(".config/user-dirs.dirs"),
            format!("XDG_PICTURES_DIR=\"{}\"\n", config.display()),
        )
        .unwrap();
        assert_eq!(shots_dir(env(&[("HOME", home)])).unwrap(), config);

        assert!(matches!(shots_dir(env(&[])), Err(SaveError::NoDirectory)));
    }

    #[test]
    fn the_pictures_directory_is_read_in_both_forms() {
        let home = Path::new("/home/u");
        let read = |text: &str| pictures_dir(text, home);
        assert_eq!(
            read("XDG_PICTURES_DIR=\"$HOME/Pictures\"\n"),
            Some(PathBuf::from("/home/u/Pictures"))
        );
        assert_eq!(
            read("  XDG_PICTURES_DIR=\"/data/pics\""),
            Some(PathBuf::from("/data/pics"))
        );
        assert_eq!(
            read("XDG_PICTURES_DIR=\"$HOME/\""),
            Some(PathBuf::from("/home/u"))
        );
        assert_eq!(read("# XDG_PICTURES_DIR=\"/x\"\n"), None);
        assert_eq!(read("XDG_PICTURES_DIR=\"Pictures\""), None, "relative");
        assert_eq!(read("XDG_PICTURES_DIR=$HOME/Pictures"), None, "unquoted");
        assert_eq!(read("XDG_MUSIC_DIR=\"$HOME/Music\""), None);
        assert_eq!(
            read("XDG_PICTURES_DIR=\"$HOME/a\"\nXDG_PICTURES_DIR=\"$HOME/b\""),
            Some(PathBuf::from("/home/u/b")),
            "the last one"
        );
    }
}
