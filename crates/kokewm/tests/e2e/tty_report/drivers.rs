// SPDX-License-Identifier: GPL-3.0-or-later
//! How a run's background drivers ended (m3-plan 7.1, 7.2; Codex's C4-06): `tty-run.sh`
//! writes a driver's exit status to its file when the driver ends by itself (not when the
//! run's end cuts it short), and s7-hang's driver writes the GPU hang tool's.

use std::fmt;

/// A background part of a run whose end the run records.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Driver {
    /// s7a-lost's `lost_driver`: its losses injected, each rebuild seen.
    Loss,
    /// s7-hang's `hang_driver`: the tool run once, kokewm's loss lines kept.
    Hang,
    /// The GPU hang tool that `hang_driver` runs.
    HangTool,
}

impl Driver {
    fn name(self) -> &'static str {
        match self {
            Self::Loss => "the loss driver",
            Self::Hang => "the hang driver",
            Self::HangTool => "the GPU hang tool",
        }
    }

    fn file(self) -> &'static str {
        match self {
            Self::Loss => "lost-driver-exit",
            Self::Hang => "hang-driver-exit",
            Self::HangTool => "hang-tool-exit",
        }
    }
}

/// How one driver ended: the status in its file, if the run has the file.
#[derive(Copy, Clone, Debug)]
pub(crate) struct DriverEnd<'a> {
    driver: Driver,
    status: Option<&'a str>,
}

impl<'a> DriverEnd<'a> {
    pub(crate) fn of(driver: Driver, status: Option<&'a str>) -> Self {
        Self { driver, status }
    }

    /// Whether it did its part: it ended by itself with 0.
    pub(crate) fn ok(self) -> bool {
        self.status == Some("0")
    }
}

impl fmt::Display for DriverEnd<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (name, file) = (self.driver.name(), self.driver.file());
        match self.status {
            Some(status) => write!(f, "{name} ended with {status} ({file})"),
            None => write!(f, "{name} did not run to its end: no {file}"),
        }
    }
}
