// SPDX-License-Identifier: GPL-3.0-or-later
//! The errors of the TTY backend.

use std::io;
use std::path::PathBuf;
use std::time::Duration;

use koke_gpu::DrmNodeId;
use smithay::backend::drm::DrmError;
use smithay::backend::session::libseat::Error as SeatError;

use super::color::ColorApplyError;
use super::output_choice::OutputChoiceError;

/// The TTY display target cannot be set up or driven. The app ends kokewm with exit code 1
/// on any of them.
#[derive(Debug, thiserror::Error)]
pub(crate) enum TtyError {
    /// libseat cannot open a session (kokewm was not started from a VT login).
    #[error("cannot open a seat session (run kokewm from a VT login): {0}")]
    Session(#[source] SeatError),
    /// The temporary event loop that waits for the seat to become active failed.
    #[error("cannot wait for the seat: {0}")]
    SeatWait(#[source] calloop::Error),
    /// The seat opened but did not become active in time.
    #[error("the seat did not become active within {0:?}")]
    SeatInactive(Duration),
    /// No GPU has a primary (display) node.
    #[error("no GPU with a display node under /dev/dri")]
    NoDisplayGpu,
    /// No usable KMS card could be selected on this seat.
    #[error("cannot select a display node: {0}")]
    SelectDisplay(#[source] io::Error),
    /// A DRM node's device file cannot be found (it is not a DRM node, or sysfs names no
    /// device file for it).
    #[error("cannot find the device file of DRM node {}:{}: {source}", node.major, node.minor)]
    NodePath {
        node: DrmNodeId,
        #[source]
        source: io::Error,
    },
    /// The seat refused to open a device.
    #[error("cannot open {path} through the seat: {source}")]
    Open {
        path: PathBuf,
        #[source]
        source: SeatError,
    },
    /// Reading the KMS state (connectors, CRTCs, planes, properties) failed.
    #[error("cannot read the KMS state: {0}")]
    Query(#[source] io::Error),
    /// The driven connector's color state cannot be written.
    #[error("cannot write the connector color state: {0}")]
    Color(#[from] ColorApplyError),
    /// An activation cannot write connector `connector`'s color state (M2 B4: the
    /// activation writes every driven connector's).
    #[error("cannot write the color state of connector {connector}: {source}")]
    HeadColor {
        connector: u32,
        #[source]
        source: ColorApplyError,
    },
    /// A Smithay DRM device or surface operation failed.
    #[error(transparent)]
    Drm(#[from] DrmError),
    /// No output can be driven as asked.
    #[error(transparent)]
    Output(#[from] OutputChoiceError),
    /// GBM cannot be set up on the KMS device.
    #[error("cannot create the GBM device: {0}")]
    Gbm(#[source] io::Error),
    /// The seat refused to switch virtual terminals.
    #[error("cannot switch to VT {vt}: {source}")]
    SwitchVt {
        vt: u32,
        #[source]
        source: SeatError,
    },
    /// libinput cannot take the input devices of the seat.
    #[error("cannot take the input devices of seat {seat}")]
    InputSeat { seat: String },
    /// libinput cannot take the input devices back once the session is active again.
    #[error("cannot take the input devices back")]
    InputResume,
}

#[cfg(test)]
mod tests {
    use std::io;

    use koke_gpu::DrmNodeId;

    use super::TtyError;

    #[test]
    fn a_node_without_a_device_file_names_the_node_and_the_cause() {
        let e = TtyError::NodePath {
            node: DrmNodeId {
                major: 226,
                minor: 1,
            },
            source: io::Error::new(io::ErrorKind::NotFound, "no device path"),
        };
        assert_eq!(
            e.to_string(),
            "cannot find the device file of DRM node 226:1: no device path"
        );
    }
}
