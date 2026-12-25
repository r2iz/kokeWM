// SPDX-License-Identifier: GPL-3.0-or-later
//! What comes out of a pipe, for a test that must not wait for it for ever.

use std::fs::File;
use std::io::Read as _;
use std::os::fd::OwnedFd;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use rustix::fs::{OFlags, fcntl_setfl};

/// The text that comes out of `from` until its writers closed it.
///
/// # Panics
/// They have not within `limit`, or it is no text.
pub fn read_all(from: OwnedFd, limit: Duration) -> String {
    // A client's own pipe does not block: a copy of the other end may be closed only later.
    fcntl_setfl(&from, OFlags::empty()).expect("the pipe's flags");
    let (tell, read) = mpsc::channel();
    thread::spawn(move || {
        let mut text = String::new();
        let done = File::from(from).read_to_string(&mut text);
        let _ = tell.send(done.map(|_| text));
    });
    let text = read.recv_timeout(limit).expect("the writers closed it");
    text.expect("text")
}
