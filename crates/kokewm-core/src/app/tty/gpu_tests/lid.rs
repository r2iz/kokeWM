// SPDX-License-Identifier: GPL-3.0-or-later
//! The lid in the TTY loop (ADR-049, decision 10), on a laptop with a monitor plugged in: the
//! panel goes off with the lid closed and comes back, lit, as the lid opens or the monitor
//! goes.

use koke_gpu::testing::GpuSlot;

use super::heads::small;
use super::{LIMITS, Session};
use crate::app::output_change::{HeadSettings, HeadWanted, HeadsBackend as _, HeadsChangeOutcome};
use crate::app::tty::devices::SetsDevices;
use crate::app::tty::outputs::HeadFacts;
use crate::backend::tty::input::configure::Outcome;
use crate::backend::tty::output_choice::ConnectorFacts;
use crate::input::device::DeviceSettings;
use crate::input::switch::{Switch, SwitchTurned};
use crate::input::{DeviceId, DeviceInfo, InputEvent};
use crate::output::configure::HeadId;
use crate::testkit::fake_tty::{dp2_connector, dp4_connector};

const PANEL: HeadId = HeadId(535);
const MONITOR: HeadId = HeadId(521);
const LID: DeviceId = DeviceId(1);

/// A seat whose devices have no settings.
struct NoSettings;

impl SetsDevices for NoSettings {
    fn set(&mut self, _: DeviceId, _: &DeviceSettings) -> Vec<Outcome> {
        Vec::new()
    }
}

impl Session {
    /// A laptop with its lid open and a monitor plugged in, `[outputs]` holding `outputs`.
    fn start_laptop(dir: &tempfile::TempDir, outputs: &str) -> Self {
        let text = format!("[outputs]\n{outputs}\n");
        std::fs::write(dir.path().join("config.toml"), text).expect("written");
        let path = dir.path().to_str().expect("a UTF-8 path");
        let panel = ConnectorFacts {
            name: "eDP-1".into(),
            ..small(dp4_connector(), 320, 240)
        };
        let heads = [small(dp2_connector(), 600, 360), panel];
        let heads = heads.map(|connector| HeadFacts::read(connector, None));
        let mut s = Self::start_heads(&["--config-dir", path], LIMITS, heads.into());
        let lid = DeviceInfo {
            lid: true,
            ..DeviceInfo::new(LID, "Lid Switch")
        };
        s.app.input.devices.added(&lid, &mut NoSettings);
        s.until_no_flip_pending("the first frames are flipped");
        s
    }

    fn turn_lid(&mut self, closed: bool) {
        let turned = SwitchTurned {
            device: LID,
            switch: Switch::Lid,
            on: closed,
        };
        self.app.input.devices.turned(turned);
        self.app.on_input(InputEvent::Switch(turned));
        self.iterate(None);
    }

    /// An output-management client applies `asks`, and the other heads as they are shown.
    fn change_heads(&mut self, asks: &[(HeadId, HeadWanted)]) {
        let change = self.heads_change(asks);
        let outcome = self.app.change_heads(&change);
        assert!(
            matches!(outcome, HeadsChangeOutcome::Applied),
            "{outcome:?}"
        );
        self.iterate(None);
    }
}

#[test]
fn a_closed_lid_leaves_the_desktop_to_the_monitor_while_there_is_one() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start_laptop(&dir, "panel_off_when_lid_closed = true");
    assert_eq!(s.heads_on(), [MONITOR, PANEL]);

    s.turn_lid(true);
    assert_eq!(s.heads_on(), [MONITOR]);

    s.app.kms.set_connected(MONITOR.0, false);
    s.udev.connectors_changed();
    s.until_app("the panel is back", |s| s.heads_on() == [PANEL]);

    s.app.kms.set_connected(MONITOR.0, true);
    s.udev.connectors_changed();
    s.until_app("the monitor is back", |s| s.heads_on() == [MONITOR]);

    s.turn_lid(false);
    assert_eq!(s.heads_on(), [MONITOR, PANEL]);
}

/// The panel went off for the idleness before the lid was closed, and the input since then
/// woke only the monitor.
#[test]
fn the_panel_is_lit_as_the_lid_opens_though_it_was_idle_when_it_closed() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start_laptop(&dir, "panel_off_when_lid_closed = true");
    s.app.runtime.state_mut().dpms_idle();
    s.until_app("the heads are off", |s| s.heads_on().is_empty());

    s.turn_lid(true);
    assert_eq!(s.heads_on(), [], "closing the lid wakes nothing");
    s.app.runtime.state_mut().user_activity();
    s.until_app("the monitor is on", |s| s.heads_on() == [MONITOR]);

    s.turn_lid(false);
    assert_eq!(s.heads_on(), [MONITOR, PANEL]);
}

/// An output-management client that changes something else gives every head back as it was
/// told of it, the covered panel as disabled.
#[test]
fn a_client_that_leaves_the_covered_panel_off_does_not_keep_it_off() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start_laptop(&dir, "panel_off_when_lid_closed = true");
    s.turn_lid(true);

    s.change_heads(&[]);
    assert_eq!(s.heads_on(), [MONITOR]);

    s.turn_lid(false);
    assert_eq!(s.heads_on(), [MONITOR, PANEL]);
}

#[test]
fn a_panel_enabled_under_the_lid_is_lit_as_it_opens() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start_laptop(&dir, "panel_off_when_lid_closed = true");
    s.change_heads(&[(PANEL, HeadWanted::Disabled)]);
    s.turn_lid(true);
    s.turn_lid(false);
    assert_eq!(s.heads_on(), [MONITOR], "off for a client, not the lid");

    s.turn_lid(true);
    s.change_heads(&[(PANEL, HeadWanted::Enabled(HeadSettings::default()))]);
    assert_eq!(s.heads_on(), [MONITOR]);
    s.turn_lid(false);
    assert_eq!(s.heads_on(), [MONITOR, PANEL]);
}

#[test]
fn a_closed_lid_changes_no_head_unless_asked() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start_laptop(&dir, "");
    s.turn_lid(true);
    assert_eq!(s.heads_on(), [MONITOR, PANEL]);
}
