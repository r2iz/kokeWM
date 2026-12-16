// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: the variable refresh a head's clock paces with, and its cursor's throttle
//! (m5a-tables 4.5).

use std::time::Duration;

use koke_time::MonoTime;
use koke_timing::VariableRefresh;

use super::{HeadPacing, VrrDrive};
use crate::app::tty::vrr::VrrCapability;
use crate::backend::tty::edid::vrr::{VrrRange, VrrRangeError, VrrRangeSource};

/// DP-2's range at 144 Hz: 48-160 Hz, VRR's fastest the mode's 143.998 Hz.
const DP2: VrrCapability = VrrCapability::Capable {
    range: VrrRange {
        min_hz: 48,
        max_hz: 160,
        source: VrrRangeSource::Edid14Range,
    },
    max_mhz: 143_998,
};
/// 1 / 143.998 Hz, in whole nanoseconds.
const SHORTEST: Duration = Duration::from_nanos(6_944_540);
/// 1 / 48 Hz.
const LONGEST: Duration = Duration::from_nanos(20_833_333);

fn s(secs: f64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_secs_f64(secs))
}

fn throttled(wait: Duration) -> Option<VariableRefresh> {
    Some(VariableRefresh {
        shortest: SHORTEST,
        cursor_wait: Some(wait),
    })
}

const FREE: Option<VariableRefresh> = Some(VariableRefresh {
    shortest: SHORTEST,
    cursor_wait: None,
});

/// m5a-tables 4.5's rows, and m5a-plan 3 の 19: only VRR applied paces at a variable refresh
/// (the shortest interval of the range in the mode), and the cursor waits only while the
/// content runs at the rate VRR gives it.
#[test]
fn the_table_of_the_cursors_throttle() {
    let requests = VrrDrive {
        content_requests: true,
        always: false,
    };
    let always = VrrDrive {
        content_requests: false,
        always: true,
    };
    let neither = VrrDrive {
        content_requests: false,
        always: false,
    };
    // (what, applied, drive, content last changed, now, the variable refresh)
    let rows = [
        ("not applied", Some(false), requests, None, s(10.0), None),
        ("no flip yet", None, requests, None, s(10.0), None),
        (
            "the content requests VRR",
            Some(true),
            requests,
            None,
            s(10.0),
            throttled(LONGEST),
        ),
        (
            "always, content in the last second",
            Some(true),
            always,
            Some(s(9.5)),
            s(10.0),
            throttled(LONGEST),
        ),
        (
            "always, the content still for a second",
            Some(true),
            always,
            Some(s(9.0)),
            s(10.0),
            FREE,
        ),
        (
            "always, no content ever",
            Some(true),
            always,
            None,
            s(10.0),
            FREE,
        ),
        (
            "neither (VRR leaving)",
            Some(true),
            neither,
            Some(s(9.9)),
            s(10.0),
            FREE,
        ),
    ];
    for (what, applied, drive, content_at, now, expected) in rows {
        let mut pacing = HeadPacing::default();
        pacing.set_drive(drive);
        if let Some(at) = content_at {
            pacing.content_changed(at);
        }
        assert_eq!(pacing.variable(applied, DP2, None, now), expected, "{what}");
    }
}

/// `[vrr] cursor_max_interval_ms` shortens the cursor's wait, never lengthens it past the
/// longest interval of the range.
#[test]
fn the_cursors_longest_wait_can_be_shortened() {
    let pacing = HeadPacing::default();
    let now = s(1.0);
    let short = Duration::from_millis(10);
    assert_eq!(
        pacing.variable(Some(true), DP2, Some(short), now),
        throttled(short)
    );
    assert_eq!(
        pacing.variable(Some(true), DP2, Some(Duration::from_millis(50)), now),
        throttled(LONGEST)
    );
}

/// A head that cannot run at a variable refresh paces at its fixed refresh, whatever its last
/// flip says (a presenter of another monitor's).
#[test]
fn a_head_that_cannot_vary_paces_at_its_fixed_refresh() {
    let pacing = HeadPacing::default();
    for capability in [
        VrrCapability::NotCapable,
        VrrCapability::NoRange(None),
        VrrCapability::NoRange(Some(VrrRangeError::NoBaseBlock)),
    ] {
        assert_eq!(
            pacing.variable(Some(true), capability, None, s(1.0)),
            None,
            "{capability:?}"
        );
    }
}
