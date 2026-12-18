// SPDX-License-Identifier: GPL-3.0-or-later
//! Translate a backend scroll into the seat's two-axis frame.

use super::{AxisFrame, AxisSource};
use smithay::backend::input::{
    Axis, AxisSource as SmithayAxisSource, InputBackend, PointerAxisEvent,
};

impl AxisFrame {
    /// One scroll event as a frame of both axes, horizontal first.
    pub(crate) fn from_event<B: InputBackend>(
        event: &impl PointerAxisEvent<B>,
        time_us: u64,
    ) -> AxisFrame {
        let source = match event.source() {
            SmithayAxisSource::Wheel => AxisSource::Wheel,
            SmithayAxisSource::Finger => AxisSource::Finger,
            SmithayAxisSource::Continuous => AxisSource::Continuous,
            SmithayAxisSource::WheelTilt => AxisSource::WheelTilt,
        };
        // Only fingers and continuous devices end a scroll, with a value of 0.
        let stops = matches!(source, AxisSource::Finger | AxisSource::Continuous);
        let mut frame = AxisFrame {
            source,
            relative_direction: [Axis::Horizontal, Axis::Vertical]
                .map(|axis| event.relative_direction(axis)),
            value: [0.0; 2],
            v120: [0; 2],
            stop: [false; 2],
            time_us,
        };
        for (axis, i) in [(Axis::Horizontal, 0), (Axis::Vertical, 1)] {
            let amount = event.amount(axis);
            frame.value[i] = amount.unwrap_or(0.0);
            frame.stop[i] = stops && amount == Some(0.0);
            // Both backends supply whole v120 units.
            #[expect(
                clippy::cast_possible_truncation,
                reason = "whole v120 units within i32"
            )]
            let v120 = event
                .amount_v120(axis)
                .map_or(0, |v120| v120.round() as i32);
            frame.v120[i] = v120;
        }
        frame
    }
}
