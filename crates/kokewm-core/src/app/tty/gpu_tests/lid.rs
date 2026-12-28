// SPDX-License-Identifier: GPL-3.0-or-later
//! The lid in the TTY loop (ADR-049, decision 10), on a laptop with a monitor plugged in: the
//! panel goes off with the lid closed and comes back, lit, as the lid opens or the monitor
//! goes, or is put off. The panel lists a mode KMS does not drive it in: what is asked of a
//! panel nobody sees is tried first, and the last head left is lit as it was if it cannot be as
//! wanted.

mod colors;
mod dark;
mod rest;
mod walk;

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use koke_gpu::testing::GpuSlot;
use koke_ipc::{OutputSelector, Request, Response, Value};

use super::heads::small;
use super::output_change::mode;
use super::{LIMITS, Session};
use crate::app::ipc::answer;
use crate::app::output_change::{
    HeadMode, HeadScale, HeadSettings, HeadWanted, HeadsBackend as _, HeadsChangeOutcome,
    HeadsChangeRefusal, OutputChange, OutputChangeError,
};
use crate::app::power::PowerAsk;
use crate::app::profiles::{ModeSpec, OutputSettings};
use crate::app::tty::devices::SetsDevices;
use crate::app::tty::outputs::HeadFacts;
use crate::app::virtual_outputs;
use crate::backend::tty::input::configure::Outcome;
use crate::backend::tty::output_choice::{ConnectorFacts, ModeFacts};
use crate::config::InputConfig;
use crate::input::device::DeviceSettings;
use crate::input::switch::{Switch, SwitchTurned};
use crate::input::{DeviceId, DeviceInfo, InputEvent};
use crate::output::configure::HeadId;
use crate::testkit::fake_scanout::DrawFailure;
use crate::testkit::fake_tty::{
    ConfigRefusal, FakeKms, dp2_connector, dp4_connector, hdmi_a2_connector, mode_facts,
};
use crate::testkit::tty_journal::{DeviceState, TtyJournal};

const PANEL: HeadId = HeadId(535);
const MONITOR: HeadId = HeadId(521);
/// A second monitor.
const OTHER: HeadId = HeadId(548);
const LID: DeviceId = DeviceId(1);

/// The mode the panel lists beside its 60 Hz, and KMS refuses to drive it in.
fn fast() -> ModeFacts {
    mode_facts(320, 240, 120_000, false)
}

/// A mode of the panel's that nothing asks for unless a test does.
fn slow() -> ModeFacts {
    mode_facts(320, 240, 50_000, false)
}

/// A second monitor that is not plugged in yet.
fn unplugged_other() -> ConnectorFacts {
    ConnectorFacts {
        connected: false,
        ..small(hdmi_a2_connector(), 320, 240)
    }
}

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
        Self::start_laptop_and(dir, outputs, Vec::new())
    }

    /// [`Self::start_laptop`] with `more` heads.
    fn start_laptop_and(dir: &tempfile::TempDir, outputs: &str, more: Vec<ConnectorFacts>) -> Self {
        Self::start_laptop_on(dir, outputs, more, None, &Rc::default())
    }

    /// [`Self::start_laptop_and`], with the EDID `panel_edid` of the panel, and out of file
    /// descriptors for its frames while `out_of_fds`.
    fn start_laptop_on(
        dir: &tempfile::TempDir,
        outputs: &str,
        more: Vec<ConnectorFacts>,
        panel_edid: Option<&[u8]>,
        out_of_fds: &Rc<Cell<bool>>,
    ) -> Self {
        let monitors = more.into_iter().chain([small(dp2_connector(), 600, 360)]);
        let monitors = monitors.collect();
        Self::start_laptop_beside(dir, outputs, monitors, panel_edid, out_of_fds, |_| {})
    }

    /// The same beside `monitors` only, KMS `set` before it is asked for anything.
    fn start_laptop_beside(
        dir: &tempfile::TempDir,
        outputs: &str,
        monitors: Vec<ConnectorFacts>,
        panel_edid: Option<&[u8]>,
        out_of_fds: &Rc<Cell<bool>>,
        set: impl FnOnce(&mut FakeKms),
    ) -> Self {
        let text = format!("[outputs]\n{outputs}\n");
        std::fs::write(dir.path().join("config.toml"), text).expect("written");
        let path = dir.path().to_str().expect("a UTF-8 path");
        let mut panel = ConnectorFacts {
            name: "eDP-1".into(),
            ..small(dp4_connector(), 320, 240)
        };
        panel.modes.extend([fast(), slow()]);
        let monitors = monitors.into_iter();
        let heads = (monitors.map(|connector| HeadFacts::read(connector, None)))
            .chain([HeadFacts::read(panel, panel_edid)])
            .collect();
        let cfg = super::config(&["--config-dir", path]);
        let journal = TtyJournal::new();
        let (mut parts, validation) =
            super::parts_on(&cfg, LIMITS, &journal, DeviceState::new(), heads);
        set(&mut parts.kms);
        let fails = Rc::clone(out_of_fds);
        parts.chains = super::chains_then(parts.chains, move |connector, mut chain| {
            if connector == PANEL.0 && fails.get() {
                chain.fail_draws(Some(DrawFailure::OutOfFds));
            }
            Ok(chain)
        });
        let mut s = Self::from_parts(&cfg, parts, journal, validation);
        s.add_lid();
        s.until_no_flip_pending("the first frames are flipped");
        s
    }

    fn add_lid(&mut self) {
        let lid = DeviceInfo {
            lid: true,
            ..DeviceInfo::new(LID, "Lid Switch")
        };
        let settings = InputConfig::default();
        let devices = &mut self.app.input.devices;
        devices.added(&lid, &settings, &mut NoSettings);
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

    /// KMS does not drive the panel in [`fast`], and its TEST tells so if it `tells`.
    fn refuse_fast(&mut self, tells: bool) {
        self.app.kms.refuse_chains_in(PANEL.0, fast());
        if tells {
            self.app.kms.refuse_configurations(ConfigRefusal::Mode {
                connector: PANEL.0,
                mode: fast(),
            });
        }
    }

    /// KMS drives `head` in no mode.
    fn refuse_all_of(&mut self, head: HeadId) {
        let connector = self.app.kms.connector(head.0).expect("a connector");
        for mode in connector.modes {
            self.app.kms.refuse_chains_in(head.0, mode);
        }
    }

    fn unplug(&mut self, head: HeadId) {
        self.app.kms.set_connected(head.0, false);
        self.udev.connectors_changed();
    }

    /// `head` is unplugged, and the loop took it in just now.
    fn unplugged(&mut self, head: HeadId) {
        self.unplug(head);
        self.until_app("it went", |s| s.app.identity_of(head).is_none());
    }

    /// `head` is plugged in, and the loop took it in just now.
    fn plugged(&mut self, head: HeadId) {
        self.app.kms.set_connected(head.0, true);
        self.udev.connectors_changed();
        self.until_app("it came", |s| s.app.identity_of(head).is_some());
    }

    /// `head` is unplugged, and plugged in again once `meanwhile` is done.
    fn replug(&mut self, head: HeadId, meanwhile: impl FnOnce(&mut Self)) {
        self.unplug(head);
        self.until_app("it went", |s| !s.heads_on().contains(&head));
        meanwhile(self);
        self.app.kms.set_connected(head.0, true);
        self.udev.connectors_changed();
        self.run_for(Duration::from_millis(1_500));
    }

    /// `kokectl output NAME|all power on|off`, `head` of one or all.
    fn power(&mut self, head: Option<HeadId>, on: bool) {
        let output = head.map_or(OutputSelector::All, |head| {
            OutputSelector::Named(self.app.name_of(head))
        });
        let answered = answer(&mut self.app, Request::OutputPower { output, on });
        assert_eq!(answered, Response::Ok(Value::Null));
        self.iterate(None);
        self.until_no_flip_pending("the power is as asked");
        self.iterate(None);
    }

    /// Output-power clients ask `ask` of `heads`.
    fn clients_ask(&mut self, heads: &[HeadId], ask: PowerAsk) {
        let state = self.app.runtime.state_mut();
        for head in heads {
            let output = state.outputs.by_head(*head).expect("an output");
            state.request_output_power(output, ask);
        }
        self.iterate(None);
        self.until_no_flip_pending("the power is as asked");
        self.iterate(None);
    }

    /// The refresh the panel is lit at, in millihertz.
    fn panel_refresh(&self) -> Option<u32> {
        Some(self.app.shown.enabled(PANEL)?.mode.refresh_mhz)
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

/// The panel in [`fast`], for an output-management client.
fn in_fast() -> HeadWanted {
    HeadWanted::Enabled(HeadSettings {
        mode: Some(HeadMode::Listed(mode(320, 240, 120_000))),
        ..HeadSettings::default()
    })
}

/// `outputs.toml` wants the panel in [`fast`].
fn save_fast(dir: &tempfile::TempDir) {
    let text = "[[output]]\nmatch = { connector = \"eDP-1\" }\nmode = \"320x240@120\"\n";
    std::fs::write(dir.path().join("outputs.toml"), text).expect("written");
}

/// The panel in [`fast`], for kokectl.
fn to_fast() -> OutputChange {
    OutputChange {
        output: "eDP-1".into(),
        settings: OutputSettings {
            mode: Some(ModeSpec {
                width: 320,
                height: 240,
                refresh_mhz: Some(120_000),
            }),
            ..OutputSettings::default()
        },
        save: true,
    }
}

/// KMS is asked about the covered panel's new mode as if the lid were open: whether it would be
/// lit is known before nobody can see it.
#[test]
fn a_mode_the_covered_panel_cannot_show_is_refused() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start_laptop(&dir, "panel_off_when_lid_closed = true");
    s.refuse_fast(true);
    s.turn_lid(true);
    let saved = || std::fs::read_to_string(dir.path().join("outputs.toml")).ok();
    let before = saved();

    let change = s.heads_change(&[(PANEL, in_fast())]);
    let tested = s.app.test_heads(&change);
    assert!(
        matches!(tested, Err(HeadsChangeRefusal::Test(_))),
        "{tested:?}"
    );
    let applied = s.app.change_heads(&change);
    assert!(
        matches!(
            applied,
            HeadsChangeOutcome::Refused(HeadsChangeRefusal::Test(_))
        ),
        "{applied:?}"
    );
    let asked = s.app.test_outputs(&[to_fast()]);
    assert!(
        matches!(asked, Err(OutputChangeError::Refused(_))),
        "{asked:?}"
    );
    let asked = s.app.change_output(&to_fast());
    assert!(
        matches!(asked, Err(OutputChangeError::Refused(_))),
        "{asked:?}"
    );
    assert_eq!(saved(), before, "nothing is saved");

    s.unplug(MONITOR);
    s.until_app("the panel is back", |s| s.heads_on() == [PANEL]);
    assert_eq!(s.panel_refresh(), Some(60_000));
}

/// Nothing is asked of the covered panel: whatever KMS says of it, the monitor's change is
/// carried out.
#[test]
fn a_change_of_the_monitor_asks_nothing_about_the_covered_panel() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start_laptop(&dir, "panel_off_when_lid_closed = true");
    s.turn_lid(true);
    s.app
        .kms
        .refuse_configurations(ConfigRefusal::LitCrtcs { max: 1 });
    let moved = HeadWanted::Enabled(HeadSettings {
        scale: HeadScale::of(2.0),
        ..HeadSettings::default()
    });
    s.change_heads(&[(MONITOR, moved)]);
    assert_eq!(s.heads_on(), [MONITOR]);
}

/// The TEST took the mode, and KMS refuses it once the panel is the last head left.
#[test]
fn the_last_head_is_lit_as_it_was_if_it_cannot_be_as_wanted() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start_laptop(&dir, "panel_off_when_lid_closed = true");
    s.turn_lid(true);
    s.change_heads(&[(PANEL, in_fast())]);
    s.refuse_fast(false);

    s.unplug(MONITOR);
    s.until_app("the panel is back", |s| s.heads_on() == [PANEL]);
    assert_eq!(s.panel_refresh(), Some(60_000));

    // It is what is wanted from now on: a later change does not ask the other mode again.
    let scaled = OutputChange {
        output: "eDP-1".into(),
        settings: OutputSettings {
            scale: Some(koke_geom::Scale120::from_f64_rounded(2.0).expect("a scale")),
            ..OutputSettings::default()
        },
        save: false,
    };
    s.app.change_output(&scaled).expect("the scale changes");
    s.turn_lid(false);
    assert_eq!(s.heads_on(), [PANEL]);
    assert_eq!(s.panel_refresh(), Some(60_000));
}

/// A virtual monitor shows nothing here: beside it alone the panel is lit, as it was if it cannot
/// be as wanted.
#[test]
fn the_last_head_is_lit_beside_a_virtual_monitor() {
    let _slot = GpuSlot::acquire();
    for refused in [false, true] {
        let dir = tempfile::tempdir().expect("a directory");
        let mut s = Session::start_laptop(&dir, "panel_off_when_lid_closed = true");
        let size = virtual_outputs::mode(640, 480, 60).expect("a mode");
        let state = s.app.runtime.state_mut();
        state.want_virtual_output(size).expect("room");
        s.until_app("the virtual monitor comes", |s| {
            let mut outputs = s.app.runtime.state().outputs.iter();
            outputs.any(|(_, entry)| entry.is_virtual)
        });
        s.turn_lid(true);
        assert_eq!(s.heads_on(), [MONITOR]);
        if refused {
            s.change_heads(&[(PANEL, in_fast())]);
            s.refuse_fast(false);
        }

        s.unplug(MONITOR);
        s.until_app("the panel is back", |s| s.heads_on() == [PANEL]);
        assert_eq!(s.panel_refresh(), Some(60_000));
    }
}

/// The same without a lid: the monitor goes, and the head left is refused as it is wanted.
#[test]
fn the_last_head_is_lit_without_a_lid_too() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start_laptop(&dir, "");
    s.replug(PANEL, |s| {
        save_fast(&dir);
        s.refuse_fast(true);
    });
    assert_eq!(s.heads_on(), [MONITOR], "refused, and the monitor shows on");
    assert_eq!(s.panel_refresh(), None);

    s.unplug(MONITOR);
    s.until_app("the panel is lit", |s| s.heads_on() == [PANEL]);
    assert_eq!(s.panel_refresh(), Some(60_000));
}

/// KMS drove the last head in no way; as the session comes back it does, if not as wanted.
#[test]
fn the_last_head_is_lit_as_the_session_comes_back() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start_laptop(&dir, "");
    s.replug(PANEL, |s| {
        save_fast(&dir);
        s.refuse_all_of(PANEL);
    });
    s.unplug(MONITOR);
    s.until_app("nothing is lit", |s| s.heads_on().is_empty());

    s.pause();
    s.iterate(None);
    s.app.kms.accept_chains(PANEL.0);
    s.refuse_fast(true);
    s.activate();
    s.until_app("the panel is lit", |s| s.heads_on() == [PANEL]);
    assert_eq!(s.panel_refresh(), Some(60_000));
}

/// A monitor put off by name is lit still, and shows nothing.
#[test]
fn the_last_head_is_lit_beside_a_monitor_put_off_by_name() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start_laptop(&dir, "panel_off_when_lid_closed = true");
    s.turn_lid(true);
    s.change_heads(&[(PANEL, in_fast())]);
    s.refuse_fast(false);

    s.power(Some(MONITOR), false);
    assert_eq!(s.heads_on(), [PANEL]);
    assert_eq!(s.panel_refresh(), Some(60_000));
}

/// All was put off under the lid, and what is wanted of the panel is refused as it opens.
#[test]
fn a_refused_panel_is_lit_as_the_lid_opens_over_outputs_put_off() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start_laptop(&dir, "panel_off_when_lid_closed = true");
    s.turn_lid(true);
    s.change_heads(&[(PANEL, in_fast())]);
    s.refuse_fast(false);
    s.power(None, false);
    assert_eq!(s.heads_on(), []);

    s.turn_lid(false);
    s.until_app("the panel is lit", |s| s.heads_on() == [PANEL]);
    assert_eq!(s.panel_refresh(), Some(60_000));
}

/// The panel was refused while the monitor showed the desktop, and that was put off since: by its
/// name, which leaves the light to the panel, or with all outputs, until the lid opens.
#[test]
fn a_panel_refused_before_is_lit_once_the_monitor_is_off() {
    let _slot = GpuSlot::acquire();
    for monitor in [Some(MONITOR), None] {
        let dir = tempfile::tempdir().expect("a directory");
        let mut s = Session::start_laptop(&dir, "panel_off_when_lid_closed = true");
        s.replug(PANEL, |s| {
            save_fast(&dir);
            s.refuse_fast(true);
        });
        assert_eq!(s.heads_on(), [MONITOR]);
        s.power(monitor, false);
        if monitor.is_none() {
            assert_eq!(s.heads_on(), [], "as asked");
            s.turn_lid(true);
            assert_eq!(s.heads_on(), [], "it lights nothing");
            s.turn_lid(false);
        }
        s.until_app("the panel is lit", |s| s.heads_on() == [PANEL]);
        assert_eq!(s.panel_refresh(), Some(60_000));
        s.end();
    }
}

/// The way that lights the last head has to wait for file descriptors: it is wanted until then.
#[test]
fn the_last_head_is_lit_once_there_are_files_for_it() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let out_of_fds = Rc::new(Cell::new(false));
    let outputs = "panel_off_when_lid_closed = true";
    let mut s = Session::start_laptop_on(&dir, outputs, Vec::new(), None, &out_of_fds);
    s.turn_lid(true);
    s.change_heads(&[(PANEL, in_fast())]);
    s.refuse_fast(false);
    out_of_fds.set(true);
    s.unplug(MONITOR);
    s.run_for(Duration::from_millis(1_500));
    assert_eq!(s.heads_on(), []);

    out_of_fds.set(false);
    s.until_app("the panel is lit", |s| s.heads_on() == [PANEL]);
    assert_eq!(s.panel_refresh(), Some(60_000));
}

/// The mirror of a panel that cannot be lit shows the desktop itself, and is the last head then.
#[test]
fn the_mirror_of_a_head_that_cannot_be_lit_is_lit_as_the_last_head() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut other = small(hdmi_a2_connector(), 320, 240);
    other.modes.push(fast());
    let mut s = Session::start_laptop_and(&dir, "", vec![other]);
    s.unplug(MONITOR);
    s.until_app("the monitor went", |s| s.heads_on() == [PANEL, OTHER]);
    s.unplug(OTHER);
    s.until_app("the other went", |s| s.heads_on() == [PANEL]);
    s.replug(PANEL, |s| {
        let mirror = "[[output]]\nmatch = { connector = \"HDMI-A-2\" }\nmirror = \"eDP-1\"\n";
        let mirror = format!("{mirror}mode = \"320x240@120\"\n");
        std::fs::write(dir.path().join("outputs.toml"), mirror).expect("written");
        s.refuse_all_of(PANEL);
        s.app.kms.refuse_chains_in(OTHER.0, fast());
        s.app.kms.set_connected(OTHER.0, true);
    });
    s.until_app("the mirror is lit", |s| s.heads_on() == [OTHER]);
    let shown = s.app.shown.enabled(OTHER).expect("it is lit");
    assert_eq!(shown.mode.refresh_mhz, 60_000);
    assert!(shown.is_laid_out());
}

/// `kokectl output DP-2 power off`, then the lid is closed.
#[test]
fn a_monitor_put_off_by_name_leaves_the_panel_on() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start_laptop(&dir, "panel_off_when_lid_closed = true");
    s.power(Some(MONITOR), false);
    s.turn_lid(true);
    assert_eq!(s.heads_on(), [PANEL], "the only head that is on stays so");

    s.power(Some(MONITOR), true);
    assert_eq!(s.heads_on(), [MONITOR], "it shows the desktop again");
    s.power(Some(MONITOR), false);
    s.until_app("the panel is on", |s| s.heads_on() == [PANEL]);
}

/// Of two monitors, one put off, the other goes.
#[test]
fn the_panel_is_back_as_the_monitor_left_is_off() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let other = small(hdmi_a2_connector(), 320, 240);
    let lid = "panel_off_when_lid_closed = true";
    let mut s = Session::start_laptop_and(&dir, lid, vec![other]);
    assert_eq!(s.heads_on(), [MONITOR, PANEL, OTHER]);
    s.power(Some(MONITOR), false);
    s.turn_lid(true);
    assert_eq!(s.heads_on(), [OTHER]);

    s.unplug(OTHER);
    s.until_app("the panel is on", |s| s.heads_on() == [PANEL]);
}

/// The same, the other one disabled by a client that gives the panel back as disabled, which it
/// was told.
#[test]
fn the_panel_is_back_as_a_client_disables_the_only_monitor_that_is_on() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let other = small(hdmi_a2_connector(), 320, 240);
    let lid = "panel_off_when_lid_closed = true";
    let mut s = Session::start_laptop_and(&dir, lid, vec![other]);
    s.power(Some(MONITOR), false);
    s.turn_lid(true);

    s.change_heads(&[(OTHER, HeadWanted::Disabled)]);
    s.until_app("the panel is on", |s| s.heads_on() == [PANEL]);
}

/// An idle daemon puts every output off with the lid closed: no panel lights up under it.
#[test]
fn outputs_put_off_all_at_once_light_no_covered_panel() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start_laptop(&dir, "panel_off_when_lid_closed = true");
    s.turn_lid(true);

    s.power(None, false);
    assert_eq!(s.heads_on(), [], "kokectl output all power off");
    s.power(None, true);
    assert_eq!(s.heads_on(), [MONITOR]);

    s.clients_ask(&[MONITOR], PowerAsk::ExternalOff);
    assert_eq!(s.heads_on(), [], "a client's, of every output it knows");
    s.clients_ask(&[MONITOR], PowerAsk::ExplicitOn);
    assert_eq!(s.heads_on(), [MONITOR]);

    s.clients_ask(&[MONITOR], PowerAsk::ExternalOff);
    s.turn_lid(false);
    s.until_app("the panel is on", |s| s.heads_on() == [PANEL]);
}

/// The panel was put off before the lid closed over it, and is the last head left.
#[test]
fn a_panel_put_off_before_is_on_as_the_last_head_left_under_the_lid() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start_laptop(&dir, "panel_off_when_lid_closed = true");
    s.power(Some(PANEL), false);
    s.turn_lid(true);
    assert_eq!(s.heads_on(), [MONITOR]);
    s.unplug(MONITOR);
    s.until_app("the panel is on", |s| s.heads_on() == [PANEL]);
}

/// Nothing but the panel under the lid shows the desktop. It is put off with all outputs, and has
/// its output still, by which a client lets it on again.
#[test]
fn the_last_panel_under_the_lid_is_put_off_and_on_again() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start_laptop(&dir, "panel_off_when_lid_closed = true");
    s.unplugged(MONITOR);
    s.turn_lid(true);
    assert_eq!(s.heads_on(), [PANEL]);

    s.power(None, false);
    assert_eq!(s.heads_on(), [], "kokectl output all power off");
    s.power(None, true);
    assert_eq!(s.heads_on(), [PANEL]);

    s.clients_ask(&[PANEL], PowerAsk::ExternalOff);
    assert_eq!(s.heads_on(), [], "a client's");
    s.clients_ask(&[PANEL], PowerAsk::ExplicitOn);
    assert_eq!(s.heads_on(), [PANEL]);
}

/// The panel is off by name as the monitor that shows the desktop goes, and the other one there
/// cannot be lit: that one is wanted on all the same, and shows nothing.
#[test]
fn a_panel_put_off_is_on_beside_a_monitor_that_cannot_be_lit() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let lid = "panel_off_when_lid_closed = true";
    let mut s = Session::start_laptop_and(&dir, lid, vec![unplugged_other()]);
    s.refuse_all_of(OTHER);
    s.power(Some(PANEL), false);
    s.plugged(OTHER);
    assert_eq!(s.heads_on(), [MONITOR]);
    assert!(s.app.desired.enabled(OTHER).is_some(), "wanted, and dark");
    s.turn_lid(true);
    assert_eq!(s.heads_on(), [MONITOR]);

    s.unplugged(MONITOR);
    assert_eq!(s.heads_on(), [PANEL]);
    s.turn_lid(false);
    assert_eq!(s.heads_on(), [PANEL]);
}

/// The same as the lid opens: the monitor was put off by name before.
#[test]
fn an_opened_lid_lights_the_panel_beside_a_monitor_that_cannot_be_lit() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let lid = "panel_off_when_lid_closed = true";
    let mut s = Session::start_laptop_and(&dir, lid, vec![unplugged_other()]);
    s.refuse_all_of(OTHER);
    s.plugged(OTHER);
    s.power(None, false);
    assert_eq!(s.heads_on(), [], "as asked");
    s.turn_lid(true);
    assert_eq!(s.heads_on(), [], "it lights nothing");

    s.turn_lid(false);
    assert_eq!(s.heads_on(), [PANEL]);
}

/// The monitor the desktop is on under the lid is off for the idleness, or with all the others,
/// and is put off by name then: what is wanted of it is as before, and why is not. The panel is as
/// dark as long as the idleness lasts.
#[test]
fn a_dark_monitor_put_off_by_name_lights_the_covered_panel() {
    let _slot = GpuSlot::acquire();
    type Before = (&'static str, fn(&mut Session));
    let before: [Before; 2] = [
        ("idle", |s| {
            s.app.runtime.state_mut().dpms_idle();
            s.until_app("it is off", |s| s.heads_on().is_empty());
        }),
        ("all put off", |s| s.power(None, false)),
    ];
    for (what, goes_dark) in before {
        let dir = tempfile::tempdir().expect("a directory");
        let mut s = Session::start_laptop(&dir, "panel_off_when_lid_closed = true");
        s.turn_lid(true);
        goes_dark(&mut s);
        for _ in 0..3 {
            s.iterate(None);
        }
        assert_eq!(s.heads_on(), [], "{what}: it stays so");

        let off = Request::OutputPower {
            output: OutputSelector::Named("DP-2".into()),
            on: false,
        };
        assert_eq!(answer(&mut s.app, off), Response::Ok(Value::Null));
        s.iterate(None);
        if what == "idle" {
            assert_eq!(s.heads_on(), [], "{what}");
            s.app.runtime.state_mut().user_activity();
            s.iterate(None);
        }
        assert_eq!(s.heads_on(), [PANEL], "{what}");
        s.end();
    }
}

/// The monitor's power on is refused: it does not show the desktop, and the panel goes on to.
#[test]
fn a_monitor_that_cannot_be_powered_on_does_not_take_the_desktop() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start_laptop(&dir, "panel_off_when_lid_closed = true");
    s.power(Some(MONITOR), false);
    s.turn_lid(true);
    assert_eq!(s.heads_on(), [PANEL]);
    let monitor = s.app.heads.get_mut(MONITOR).expect("a head");
    let chain = monitor.output.presenter_mut().chain_mut().inner_mut();
    chain.fail_next_resume();
    let on = Request::OutputPower {
        output: OutputSelector::Named("DP-2".into()),
        on: true,
    };
    let answered = answer(&mut s.app, on);
    assert!(!matches!(answered, Response::Ok(_)), "{answered:?}");
    for _ in 0..3 {
        s.iterate(None);
    }
    assert_eq!(s.heads_on(), [PANEL]);
    s.app.runtime.state_mut().user_activity();
    for _ in 0..3 {
        s.iterate(None);
    }
    assert_eq!(
        s.heads_on(),
        [PANEL],
        "an input leaves it to an explicit on"
    );
}

/// The lid that opens over a panel it covered is the user at the laptop. The setting turned off
/// is not, nor is a switch that goes: the screens go off, and lock, when they would have.
#[test]
fn only_a_lid_that_opens_over_the_panel_is_the_users_activity() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let idle = "[power]\ndpms_timeout = 600";
    let covers = format!("panel_off_when_lid_closed = true\n{idle}");
    let mut s = Session::start_laptop(&dir, &covers);
    let idle_at = |s: &mut Session| {
        let now = s.app.runtime.now();
        (s.app.runtime.state_mut().follow_idle(now)).expect("the timeout counts down")
    };
    let set = |s: &mut Session, outputs: &str| {
        let text = format!("[outputs]\n{outputs}\n");
        std::fs::write(dir.path().join("config.toml"), text).expect("written");
        s.app.runtime.state_mut().reload_config().expect("reloaded");
        s.iterate(None);
    };
    let before = idle_at(&mut s);

    s.turn_lid(true);
    assert_eq!(s.heads_on(), [MONITOR]);
    set(&mut s, idle);
    assert_eq!(s.heads_on(), [MONITOR, PANEL], "not covered any more");
    assert_eq!(idle_at(&mut s), before, "the setting went");
    set(&mut s, &covers);
    assert_eq!(s.heads_on(), [MONITOR]);

    s.app.input.devices.removed(LID);
    s.iterate(None);
    assert_eq!(s.heads_on(), [MONITOR, PANEL], "nothing tells of a lid");
    assert_eq!(idle_at(&mut s), before, "the switch went");

    let lid = DeviceInfo {
        lid: true,
        ..DeviceInfo::new(LID, "Lid Switch")
    };
    s.app
        .input
        .devices
        .added(&lid, &InputConfig::default(), &mut NoSettings);
    s.turn_lid(true);
    s.turn_lid(false);
    assert_eq!(s.heads_on(), [MONITOR, PANEL]);
    let after = idle_at(&mut s);
    assert!(after > before, "the lid opened: {before:?} {after:?}");

    s.unplug(MONITOR);
    s.until_app("the monitor went", |s| s.heads_on() == [PANEL]);
    s.turn_lid(true);
    s.turn_lid(false);
    assert_eq!(idle_at(&mut s), after, "it covered nothing");
}
