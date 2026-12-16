// SPDX-License-Identifier: GPL-3.0-or-later
//! The probe's record: every line goes to each sink (stdout, and the --out file) and is
//! flushed at once, so that whatever ends the probe, a kill included, leaves what was
//! written. Write errors are ignored: nothing may keep the restore from running.

use std::cell::RefCell;
use std::fmt;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::Path;

pub(crate) struct Log {
    sinks: RefCell<Vec<Box<dyn Write>>>,
}

impl Log {
    pub(crate) fn new(sinks: Vec<Box<dyn Write>>) -> Self {
        Self {
            sinks: RefCell::new(sinks),
        }
    }

    /// Stdout, and `out` opened for appending (created if missing).
    pub(crate) fn stdout_and(out: Option<&Path>) -> io::Result<Self> {
        let mut sinks: Vec<Box<dyn Write>> = vec![Box::new(io::stdout())];
        if let Some(path) = out {
            sinks.push(Box::new(
                OpenOptions::new().create(true).append(true).open(path)?,
            ));
        }
        Ok(Self::new(sinks))
    }

    /// Writes `text` and a newline to every sink.
    pub(crate) fn line(&self, text: impl fmt::Display) {
        let line = format!("{text}\n");
        let Ok(mut sinks) = self.sinks.try_borrow_mut() else {
            return;
        };
        for sink in sinks.iter_mut() {
            let _ = sink.write_all(line.as_bytes()).and_then(|()| sink.flush());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::SharedBuf;

    #[test]
    fn each_line_reaches_every_sink_flushed() {
        let (a, b) = (SharedBuf::default(), SharedBuf::default());
        let log = Log::new(vec![Box::new(a.clone()), Box::new(b.clone())]);
        log.line("one");
        log.line(format_args!("two {}", 2));
        assert_eq!(a.text(), "one\ntwo 2\n");
        assert_eq!(b.text(), "one\ntwo 2\n");
        assert_eq!(a.flushes(), 2);
    }

    #[test]
    fn a_failing_sink_does_not_stop_the_others() {
        struct Broken;
        impl Write for Broken {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::Error::other("closed"))
            }
            fn flush(&mut self) -> io::Result<()> {
                Err(io::Error::other("closed"))
            }
        }
        let good = SharedBuf::default();
        let log = Log::new(vec![Box::new(Broken), Box::new(good.clone())]);
        log.line("kept");
        assert_eq!(good.text(), "kept\n");
    }
}
