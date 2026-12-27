// SPDX-License-Identifier: GPL-3.0-or-later
//! m7 dog2 (the homes, source U: Q1 and Q2): the same monitor, and when a `Place` drops a
//! window's home.

use super::{GroupId, HeadIdentity, Home, OutputInfo, PolicyOutputId, Rect};

fn monitor(make: &str, model: &str, serial: &str, connector: &str) -> HeadIdentity {
    HeadIdentity {
        make: make.into(),
        model: model.into(),
        serial: serial.into(),
        connector: connector.into(),
    }
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

/// A serial tells a monitor on any connector; without one, the connector does; one with a
/// serial is never one without; a head without an EDID is its connector; a placeholder
/// serial is a serial like any other.
#[test]
fn the_same_monitor_is_its_serial_or_else_its_connector() {
    let cases = [
        (
            monitor("IOC", "27M2V", "S1", "DP-2"),
            monitor("IOC", "27M2V", "S1", "DP-5"),
            true,
        ),
        (
            monitor("IOC", "27M2V", "S1", "DP-2"),
            monitor("IOC", "27M2V", "S2", "DP-2"),
            false,
        ),
        (
            monitor("ONK", "HTX-22HDX", "", "DP-1"),
            monitor("ONK", "HTX-22HDX", "", "DP-1"),
            true,
        ),
        (
            monitor("ONK", "HTX-22HDX", "", "DP-1"),
            monitor("ONK", "HTX-22HDX", "", "HDMI-A-2"),
            false,
        ),
        (
            monitor("IOC", "27M2V", "S1", "DP-2"),
            monitor("IOC", "27M2V", "", "DP-2"),
            false,
        ),
        (
            monitor("IOC", "27M2V", "S1", "DP-2"),
            monitor("BNQ", "GW2480", "S1", "DP-2"),
            false,
        ),
        (
            monitor("", "", "", "DP-3"),
            monitor("", "", "", "DP-3"),
            true,
        ),
        (
            monitor("", "", "", "DP-3"),
            monitor("", "", "", "DP-4"),
            false,
        ),
        (
            monitor("IOC", "27M2V", "0000000000000", "DP-2"),
            monitor("IOC", "27M2V", "0000000000000", "DP-6"),
            true,
        ),
    ];
    for (a, b, same) in cases {
        assert_eq!(a.is_same_monitor(&b), same, "{a:?} and {b:?}");
        assert_eq!(b.is_same_monitor(&a), same, "{b:?} and {a:?}");
    }
}

/// DP-1 at 0, DP-4 at 2000, each 1000 x 800, and DP-2 at 1000 when `with_home` (the home's
/// monitor, back).
fn outputs(with_home: bool) -> Vec<OutputInfo> {
    let output = |n: u32, x: f64| OutputInfo {
        id: PolicyOutputId(n),
        identity: monitor("Maker", "M", "", &format!("DP-{n}")),
        rect: rect(x, 0.0, 1000.0, 800.0),
        usable: rect(x, 0.0, 1000.0, 800.0),
        scale: 1.0,
        powered: true,
        active_group: Some(GroupId(n)),
    };
    let mut outputs = vec![output(1, 0.0), output(4, 2000.0)];
    if with_home {
        outputs.push(output(2, 1000.0));
    }
    outputs
}

/// The user's Q2 (source U) and the orchestrator's rule for it (source A): a `Place` drops
/// the home when the window lands on its home's monitor, or on another output than the one
/// it was on; a `Place` on the output it is on (a move, a maximize) keeps it, and so does
/// one onto no output or from none.
#[test]
fn a_place_drops_the_home_on_its_monitor_or_on_another_output() {
    let home = Home {
        head: monitor("Maker", "M", "", "DP-2"),
        rect: rect(1100.0, 100.0, 200.0, 100.0),
    };
    let on_1 = rect(100.0, 100.0, 200.0, 100.0);
    let elsewhere_on_1 = rect(600.0, 400.0, 200.0, 100.0);
    let all_of_1 = rect(0.0, 0.0, 1000.0, 800.0);
    let on_4 = rect(2100.0, 100.0, 200.0, 100.0);
    let on_2 = rect(1100.0, 100.0, 200.0, 100.0);
    let off = rect(-5000.0, 100.0, 200.0, 100.0);
    let away = outputs(false);
    let back = outputs(true);
    let cases = [
        (on_1, elsewhere_on_1, &away, true, "a move on the neighbor"),
        (on_1, all_of_1, &away, true, "a maximize on the neighbor"),
        (on_1, on_4, &away, false, "by hand onto a third output"),
        (on_1, off, &away, true, "onto no output"),
        (off, on_4, &away, true, "from no output"),
        (on_1, on_2, &back, false, "onto its monitor, back"),
        (
            on_1,
            elsewhere_on_1,
            &back,
            true,
            "on the neighbor, its monitor back",
        ),
        (
            on_1,
            on_4,
            &back,
            false,
            "onto a third output, its monitor back",
        ),
    ];
    for (from, to, outputs, kept, why) in cases {
        assert_eq!(home.kept_by_place(None, &from, &to, outputs), kept, "{why}");
    }
}
