// SPDX-License-Identifier: GPL-3.0-or-later
//! A window's screenshot asked for, waited for, and copied to its file (whole or not at all)
//! or the standard output (judgment-log 149, D21). kokectl asks kokeWM for the shot (`screenshot_window`) and
//! gets a ticket at once, then asks for the ticket's state every [`POLL`] on the same
//! connection until kokeWM tells it written, refuses it or tells it failed. kokeWM writes the
//! picture into its own spool (`<ticket>.png` in `kokewm-<display>-shots/` beside its socket,
//! the file 0600 in a 0700 directory); once the conversation has ended, kokectl copies it:
//! - the reply's path is taken only if it is absolute, named `<ticket>.png` for this
//!   conversation's ticket, in a directory named `*-shots` with no group or other bits;
//!   otherwise nothing is read, written or removed;
//! - the spool file must be a regular file before it is opened (lstat) and the same file
//!   once open (fstat: the same device and inode);
//! - a file is replaced whole: the picture goes into a new `.<name>.kokectl-<pid>` beside
//!   it, made as the umask allows (as grim's and tee's files are), is synced and renamed onto
//!   it, so a symbolic link there is replaced, never written through; on any failure the
//!   temporary file goes and the file stays as it was (a kokectl killed in between leaves
//!   the temporary file);
//! - the standard output gets nothing before the picture is written; a copy to it that fails
//!   midway (a closed pipe, a full disk) may leave part of the picture there (judgment-log
//!   149.11);
//! - the spool file is removed on every exit once its path was taken.

#[cfg(test)]
mod tests;

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use anyhow::{Context as _, ensure};
use koke_ipc::reply::{self, ScreenshotStatus, ScreenshotTicket};
use koke_ipc::{ErrorCode, Request, Response};

use crate::client::Conversation;

/// How long kokectl waits before it asks again for a shot's state.
const POLL: Duration = Duration::from_millis(20);

/// Where `screenshot window` puts the picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ShotOutput {
    /// This file, replaced whole.
    File(PathBuf),
    /// The standard output (`-o -`).
    Stdout,
}

/// How a window's screenshot conversation ends.
#[derive(Debug, PartialEq)]
pub(crate) enum ShotEnd {
    /// kokeWM wrote the picture of `ticket` into its spool.
    Written { ticket: String, picture: Picture },
    /// kokeWM refused the shot, or tells it failed (`failed`): its code and why.
    Refused { code: ErrorCode, message: String },
    /// An answer kokectl does not understand: why.
    Malformed(&'static str),
}

/// The picture kokeWM tells written.
#[derive(Debug, PartialEq)]
pub(crate) struct Picture {
    path: PathBuf,
    undressed: Option<String>,
    ready: bool,
}

impl Picture {
    /// What to tell of the picture on the standard error: why it was drawn without kokeWM's
    /// frame, and that it was drawn before every text and image of its frame was up.
    pub(crate) fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        if let Some(why) = &self.undressed {
            notes.push(format!(
                "the window was drawn without kokeWM's frame: {why}"
            ));
        }
        if !self.ready {
            notes.push(
                "the window was drawn before every text and image of its frame was up".into(),
            );
        }
        notes
    }

    /// Copies the picture of `ticket` to `to` (a file whole or not at all; the standard
    /// output as far as it takes it), and removes the spool file once its path is taken,
    /// whatever comes of the copy.
    pub(crate) fn deliver(&self, ticket: &str, to: &ShotOutput) -> anyhow::Result<()> {
        let path = spool_file(&self.path, ticket)?;
        let _taken = Taken(path);
        let mut picture = open_regular(path)?;
        match to {
            ShotOutput::File(file) => replace(file, &mut picture),
            ShotOutput::Stdout => {
                let mut out = io::stdout().lock();
                io::copy(&mut picture, &mut out)
                    .and_then(|_| out.flush())
                    .context("cannot write the picture to the standard output")?;
                Ok(())
            }
        }
    }
}

/// `path`, if it is `ticket`'s picture in a spool: absolute, named `<ticket>.png`, in a
/// directory named `*-shots` that has no group or other bits.
fn spool_file<'a>(path: &'a Path, ticket: &str) -> anyhow::Result<&'a Path> {
    let name = format!("{ticket}.png");
    let in_a_spool = path.is_absolute()
        && path.file_name() == Some(OsStr::new(&name))
        && path.parent().is_some_and(|dir| {
            dir.file_name()
                .and_then(OsStr::to_str)
                .is_some_and(|dir| dir.ends_with("-shots"))
                && fs::symlink_metadata(dir).is_ok_and(|d| d.is_dir() && d.mode() & 0o077 == 0)
        });
    ensure!(
        in_a_spool,
        "kokeWM named a picture that is not this shot's in its spool: {}",
        path.display()
    );
    Ok(path)
}

/// `path` opened to read, if it is a regular file before it is opened and the same file
/// once open.
fn open_regular(path: &Path) -> anyhow::Result<File> {
    let cannot = || format!("cannot read the picture {}", path.display());
    let before = fs::symlink_metadata(path).with_context(cannot)?;
    ensure!(
        before.file_type().is_file(),
        "the picture {} is not a regular file",
        path.display()
    );
    let file = File::open(path).with_context(cannot)?;
    let open = file.metadata().with_context(cannot)?;
    ensure!(
        open.file_type().is_file() && (open.dev(), open.ino()) == (before.dev(), before.ino()),
        "the picture {} changed while it was opened",
        path.display()
    );
    Ok(file)
}

/// Puts what `picture` holds in place of `file`, whole or not at all: into a new temporary
/// file beside it, synced, then renamed onto it.
pub(crate) fn replace(file: &Path, picture: &mut impl io::Read) -> anyhow::Result<()> {
    let name = file
        .file_name()
        .and_then(OsStr::to_str)
        .with_context(|| format!("{} names no file", file.display()))?;
    let dir = file
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temporary =
        Temporary::create(dir.join(format!(".{name}.kokectl-{}", std::process::id())))?;
    io::copy(picture, &mut temporary.file)
        .and_then(|_| temporary.file.sync_all())
        .with_context(|| format!("cannot write {}", temporary.path.display()))?;
    temporary.rename_onto(file)
}

/// A file kokectl made to be renamed onto another, removed when dropped unless it was.
struct Temporary {
    path: PathBuf,
    file: File,
    renamed: bool,
}

impl Temporary {
    /// A new file at `path`, made as the umask allows.
    fn create(path: PathBuf) -> anyhow::Result<Self> {
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .with_context(|| format!("cannot create {}", path.display()))?;
        Ok(Self {
            path,
            file,
            renamed: false,
        })
    }

    /// Renames the file onto `file`.
    fn rename_onto(mut self, file: &Path) -> anyhow::Result<()> {
        fs::rename(&self.path, file)
            .with_context(|| format!("cannot put the picture at {}", file.display()))?;
        self.renamed = true;
        Ok(())
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        if !self.renamed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// The spool file kokectl took, removed when dropped (kokeWM's own expiry is the fallback).
struct Taken<'a>(&'a Path);

impl Drop for Taken<'_> {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.0);
    }
}

/// The conversation of one window's screenshot: the ticket, then its state until written.
#[derive(Debug, Default)]
pub(crate) struct ShotConversation {
    ticket: Option<String>,
}

impl Conversation for ShotConversation {
    type Outcome = ShotEnd;

    fn answer(&mut self, answer: Response) -> Result<Request, ShotEnd> {
        let payload = match answer {
            Response::Ok(payload) => payload,
            Response::Error { code, message } => return Err(ShotEnd::Refused { code, message }),
        };
        let Some(ticket) = self.ticket.clone() else {
            let ticket = reply::decode::<ScreenshotTicket>(payload)
                .ok()
                .map(|t| t.ticket)
                .filter(|t| is_ticket(t))
                .ok_or(ShotEnd::Malformed("its ticket is not one"))?;
            self.ticket = Some(ticket.clone());
            return Ok(Request::ScreenshotStatus { ticket });
        };
        match reply::decode::<ScreenshotStatus>(payload) {
            Ok(ScreenshotStatus::Pending) => {
                thread::sleep(POLL);
                Ok(Request::ScreenshotStatus { ticket })
            }
            Ok(ScreenshotStatus::Written {
                path,
                undressed,
                ready,
                ..
            }) => Err(ShotEnd::Written {
                ticket,
                picture: Picture {
                    path: path.into(),
                    undressed,
                    ready,
                },
            }),
            Err(_) => Err(ShotEnd::Malformed("its state of the shot is not one")),
        }
    }
}

/// Whether `text` is a ticket: `shot-` and 16 lowercase hexadecimal digits (it names the
/// spool file kokectl takes).
fn is_ticket(text: &str) -> bool {
    text.strip_prefix("shot-").is_some_and(|hex| {
        hex.len() == 16
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}
