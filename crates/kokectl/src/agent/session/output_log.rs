// SPDX-License-Identifier: GPL-3.0-or-later
//! The start of what a process writes, in a file. The files are in the user's runtime
//! directory, whose room the desktop's sockets share, so the rest is read and dropped: the
//! process neither fills it nor stops for want of a reader.

use std::fs::{self, File};
use std::io::{self, PipeWriter, Read as _};
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle, sleep};
use std::time::Duration;

const KEPT: u64 = 64 * 1024;
/// How much of it an error message shows.
const SHOWN: usize = 1500;

pub(super) struct OutputLog {
    path: PathBuf,
    drain: JoinHandle<()>,
}

impl OutputLog {
    /// A log in a new file at `path`, and the end of the pipe the process is to write to.
    pub(super) fn create(path: PathBuf) -> io::Result<(Self, PipeWriter)> {
        let mut file = File::create(&path)?;
        let (mut output, writer) = io::pipe()?;
        let drain = thread::spawn(move || {
            // Whether or not the start could be written, the rest is read.
            let _ = io::copy(&mut (&mut output).take(KEPT), &mut file);
            let _ = io::copy(&mut output, &mut io::sink());
        });
        Ok((Self { path, drain }, writer))
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// The end of the log, for an error message; of a process that ended, with the last it
    /// wrote.
    pub(super) fn tail(&self) -> String {
        for _ in 0..50 {
            if self.drain.is_finished() {
                break;
            }
            sleep(Duration::from_millis(10));
        }
        let log = fs::read(&self.path).unwrap_or_default();
        String::from_utf8_lossy(&log[log.len().saturating_sub(SHOWN)..])
            .trim()
            .to_owned()
    }
}
