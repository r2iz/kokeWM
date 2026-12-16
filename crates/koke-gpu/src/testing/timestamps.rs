// SPDX-License-Identifier: GPL-3.0-or-later
//! The GPU timestamps of the tests (m3-plan Z3).

use crate::device::GpuDevice;

/// With `on` false, makes `device` act as a device whose queue writes no timestamps
/// (`timestampValidBits` 0): from its next submission on, marks write nothing and the
/// submissions' times are unknown ([`SubmissionTimes::Unknown`](crate::SubmissionTimes::Unknown)),
/// and [`GpuDevice::writes_timestamps`] is false. With `on` true, writes them again (to
/// measure what they cost).
pub fn write_timestamps(device: &GpuDevice, on: bool) {
    device.0.write_timestamps(on);
}
