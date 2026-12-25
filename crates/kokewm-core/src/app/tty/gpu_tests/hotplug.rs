// SPDX-License-Identifier: GPL-3.0-or-later
//! M2 O4: hotplug on the TTY, through the fake udev and the fake KMS device (m2-plan 3.25):
//! a flap moves nothing; a head that goes lets its output go (its windows move onto the
//! heads left, or wait in its place when none is left) and its global a while later; a head
//! that comes is driven where the session wants it, and the windows whose monitor it is go
//! home; the heads are laid out again as the session wants them (no gap where one went, no
//! overlap where one came; O2b's layout), their windows with them; a powered-off head holds
//! its disconnect; an activation and a wake from a suspend read the connectors again; and a
//! hundred cycles leave the census as it was.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use koke_geom::{GlobalLogical, Point, Rect, Scale120, Size};
use koke_gpu::testing::GpuSlot;
use koke_ipc::{OutputSelector, Request, Response, Value};
use koke_policy::contract;
use koke_time::Clock as _;
use tracing::Level;

use super::heads::{edid, small};
use super::{Session, since};
use crate::app::census_keys::{OUTPUT_GLOBALS, TTY_OUTPUTS};
use crate::app::clock::MonotonicClock;
use crate::app::ipc;
use crate::app::output_change::OutputChange;
use crate::app::policy::bridge::Effect;
use crate::app::profiles::OutputSettings;
use crate::app::tty::outputs::HeadFacts;
use crate::assert_census_eq;
use crate::output::configure::{HeadId, HeadIdentity};
use crate::output::hotplug::Settle;
use crate::testkit::client::{ClientToplevel, ShmContents, TestClient};
use crate::testkit::fake_scanout::DrawFailure;
use crate::testkit::fake_sleep::FakeSleep;
use crate::testkit::fake_tty::{dp2_connector, dp4_connector, hdmi_a2_connector, mode_facts};
use crate::testkit::log_capture::capture;
use crate::testkit::resume_cycles::{CYCLES, ResumeCycles};
use crate::testkit::tty_journal::TtyEntry;
use crate::wm::ops::WmOp;

/// A window's home as these tests compare it: its monitor, and where it was there.
type HomeSeen = (HeadIdentity, Rect<f64, GlobalLogical>);

const HDMI: HeadId = HeadId(548);
const DP2: HeadId = HeadId(521);
const DP4: HeadId = HeadId(535);

/// `outputs.toml`: DP-2 (by its EDID) at the origin at 1.5 (400x240 logical), DP-4 to its
/// right (320x240); HDMI-A-2 has no profile.
const OUTPUTS_TOML: &str = r#"
[[output]]
match = { make = "IOC", model = "27M2V" }
scale = 1.5
position = [0, 0]

[[output]]
match = { connector = "DP-4" }
position = [400, 0]
"#;

/// DP-2 with its masked EDID and DP-4 without one, in small modes; HDMI-A-2 unplugged.
fn desk() -> Vec<HeadFacts> {
    let mut hdmi = small(hdmi_a2_connector(), 320, 240);
    hdmi.connected = false;
    vec![
        HeadFacts::read(hdmi, None),
        HeadFacts::read(small(dp2_connector(), 600, 360), Some(&edid("DP-2"))),
        HeadFacts::read(small(dp4_connector(), 320, 240), None),
    ]
}

/// A session on [`desk`] whose changes wait `settle`, with [`OUTPUTS_TOML`] in its
/// configuration directory `dir`.
fn on_desk(dir: &tempfile::TempDir, settle: Option<Settle>) -> Session {
    on_sleeping_desk(dir, settle, FakeSleep::default())
}

/// [`on_desk`], on a machine that sleeps when the test says so (`sleep`).
fn on_sleeping_desk(dir: &tempfile::TempDir, settle: Option<Settle>, sleep: FakeSleep) -> Session {
    std::fs::write(dir.path().join("outputs.toml"), OUTPUTS_TOML).expect("written");
    let path = dir.path().to_str().expect("a UTF-8 path");
    let cfg = super::config(&["--config-dir", path]);
    let journal = crate::testkit::tty_journal::TtyJournal::new();
    let (mut parts, validation) = super::parts_on(
        &cfg,
        super::LIMITS,
        &journal,
        crate::testkit::tty_journal::DeviceState::new(),
        desk(),
    );
    if let Some(settle) = settle {
        parts.hotplug.settle = settle;
    }
    parts.sleep = Box::new(sleep);
    let mut s = Session::from_parts(&cfg, parts, journal, validation);
    s.until_no_flip_pending("the first frames are flipped");
    s
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect")
}

/// DP-4's monitor, which has no EDID: told apart by its connector.
fn dp4_monitor() -> HeadIdentity {
    HeadIdentity {
        make: String::new(),
        model: String::new(),
        serial: String::new(),
        connector: "DP-4".into(),
    }
}

impl Session {
    /// A client with one window, put on DP-4 at (420, 20).
    fn window_on_dp4(&mut self) -> (TestClient, ClientToplevel) {
        self.window_on(Point::new(420.0, 20.0), "DP-4")
    }

    /// A client with one window, put at `at`, on the output named `output`.
    fn window_on(
        &mut self,
        at: Point<f64, GlobalLogical>,
        output: &str,
    ) -> (TestClient, ClientToplevel) {
        let mut client = self.connect();
        let toplevel = client.create_toplevel().expect("a toplevel");
        self.until(&mut client, "the toplevel is configured", |_, c| {
            c.is_configured(toplevel)
        });
        client
            .ack_configure_and_attach_shm(toplevel, ShmContents::Zero)
            .expect("the buffer commit");
        self.until(&mut client, "the window is mapped", |s, _| {
            !s.app.runtime.state().windows().world().windows.is_empty()
        });
        let state = self.app.runtime.state_mut();
        let window = state.windows().world().windows[0].clone();
        let placed = Rect::new(at, window.rect.size()).expect("a frame");
        state.apply_effect(Effect::Wm(WmOp::Place(window.id, placed)));
        self.until(&mut client, "the window is on its output", |_, c| {
            c.entered_output_names(toplevel) == [output]
        });
        (client, toplevel)
    }

    /// Where the one window is, and its home's monitor and where it was there.
    fn the_window(&self) -> (Rect<f64, GlobalLogical>, Option<HomeSeen>) {
        let world = self.app.runtime.state().windows().world();
        let [window] = &world.windows[..] else {
            panic!("one window, not {:?}", world.windows);
        };
        let home = window.home.as_ref();
        (window.rect, home.map(|h| (h.head().clone(), h.recorded())))
    }

    /// `head` is plugged in or unplugged, and the device says so.
    fn plug(&mut self, head: HeadId, connected: bool) {
        self.app.kms.set_connected(head.0, connected);
        self.udev.connectors_changed();
    }

    /// Iterates with `client` until `head` is driven or not, as `driven` says.
    fn until_driven(&mut self, client: &mut TestClient, head: HeadId, driven: bool) {
        self.until(client, "the head follows its connector", |s, _| {
            s.driven().contains_key(&head) == driven
        });
    }

    /// DP-4 goes, and its window with it.
    fn unplug_dp4(&mut self, client: &mut TestClient) {
        self.plug(DP4, false);
        self.until_driven(client, DP4, false);
    }

    /// DP-4 comes back, and its window goes home.
    fn replug_dp4(&mut self, client: &mut TestClient) {
        self.plug(DP4, true);
        self.until_driven(client, DP4, true);
        self.until(client, "the window is home", |s, _| {
            s.the_window().1.is_none()
        });
    }

    /// The logical rectangles of the driven heads' outputs, by head.
    fn rects(&self) -> Vec<(HeadId, (i32, i32, i32, i32))> {
        self.driven()
            .into_iter()
            .map(|(head, (output, _))| {
                let (x, y, _, w, h) = self.layout(output);
                (head, (x, y, w, h))
            })
            .collect()
    }

    /// Iterates with `client` for `d` at least.
    fn run_with(&mut self, client: &mut TestClient, d: Duration) {
        let start = MonotonicClock.now();
        self.until(client, "time passes", |_, _| since(start) >= d);
    }
}

/// m2-plan O4: a head that goes and comes back before its disconnect settles, and one that
/// comes and goes before its connect settles, move nothing: no head is turned off or on, the
/// window stays where it is, and nothing is pending afterwards.
#[test]
fn a_flap_moves_nothing() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let long = Settle {
        connect: Duration::from_secs(1),
        disconnect: Duration::from_secs(1),
    };
    let mut s = on_desk(&dir, Some(long));
    let (mut client, toplevel) = s.window_on_dp4();
    let driven = s.driven();
    let told = s.app.runtime.state().policy_events().len();
    s.journal.take();

    s.plug(DP4, false);
    s.run_with(&mut client, Duration::from_millis(300));
    assert!(
        s.app.hotplug_timer.is_armed(),
        "DP-4's disconnect is pending"
    );
    s.plug(DP4, true);
    s.iterate(Some(&mut client));
    s.plug(HDMI, true);
    s.run_with(&mut client, Duration::from_millis(300));
    s.plug(HDMI, false);
    s.iterate(Some(&mut client));
    assert!(!s.app.hotplug_timer.is_armed(), "nothing is pending");
    s.run_with(&mut client, Duration::from_millis(1_500));

    assert_eq!(s.driven(), driven);
    let entries = s.journal.take();
    assert!(
        !entries
            .iter()
            .any(|e| matches!(e, TtyEntry::CreateChain { .. } | TtyEntry::CrtcOff(_))),
        "{entries:?}"
    );
    assert_eq!(s.the_window(), (rect(420.0, 20.0, 64.0, 48.0), None));
    assert_eq!(client.entered_output_names(toplevel), ["DP-4"]);
    assert_eq!(
        s.app.runtime.state().policy_events().len(),
        told,
        "the policy is told nothing"
    );
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// m2-plan 3.25 (S6a, 2026-10-07): the AV amplifier's connector went for about 2 s at each
/// power cycle and came back with the same monitor, its EDID stating the physical size
/// after one cycle and none after the next. Such a flap keeps the head's output, global and
/// window: no head is made anew or turned off, and the policy is told nothing.
#[test]
fn a_monitor_back_from_a_flap_without_its_size_keeps_its_output() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let quick = Settle {
        connect: Duration::from_millis(300),
        disconnect: Duration::from_secs(1),
    };
    let mut s = on_desk(&dir, Some(quick));
    let (mut client, toplevel) = s.window_on_dp4();
    let driven = s.driven();
    let told = s.app.runtime.state().policy_events().len();
    s.journal.take();

    for size_mm in [(0, 0), (530, 300)] {
        s.plug(DP4, false);
        s.run_with(&mut client, Duration::from_millis(200));
        let mut back = s.app.kms.connector(DP4.0).expect("DP-4");
        back.size_mm = size_mm;
        let connectors = [HDMI, DP2, DP4].map(|head| match head {
            DP4 => back.clone(),
            other => s.app.kms.connector(other.0).expect("a connector"),
        });
        s.app.kms.set_connectors(connectors.to_vec());
        s.plug(DP4, true);
        s.run_with(&mut client, Duration::from_millis(600));
        assert!(!s.app.hotplug_timer.is_armed(), "{size_mm:?}: settled");
    }

    assert_eq!(s.driven(), driven);
    let entries = s.journal.take();
    assert!(
        !entries
            .iter()
            .any(|e| matches!(e, TtyEntry::CreateChain { .. } | TtyEntry::CrtcOff(_))),
        "{entries:?}"
    );
    assert_eq!(s.census().count(OUTPUT_GLOBALS), 2);
    assert_eq!(s.the_window(), (rect(420.0, 20.0, 64.0, 48.0), None));
    assert_eq!(client.entered_output_names(toplevel), ["DP-4"]);
    assert_eq!(
        s.app.runtime.state().policy_events().len(),
        told,
        "the policy is told nothing"
    );
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// B7-02 (m2-plan 3.23, ADR-019 decision 4): DP-2's monitor, which has a serial, moved to
/// HDMI-A-2 while kokeWM runs keeps there the scale kokectl gave it without `--save`, as
/// its profile does: HDMI-A-2 comes in the profile's scale while DP-2 is still there (two
/// heads show the monitor), and takes the change once DP-2 went.
#[test]
fn a_monitor_moved_to_another_connector_keeps_its_runtime_scale() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let quick = Settle {
        connect: Duration::from_millis(100),
        disconnect: Duration::from_millis(500),
    };
    let mut s = on_desk(&dir, Some(quick));
    let mut client = s.connect();
    let scaled = Request::OutputScale {
        output: "DP-2".into(),
        scale: 2.0,
        save: false,
    };
    assert_eq!(ipc::answer(&mut s.app, scaled), Response::Ok(Value::Null));
    let scale_of = |s: &Session, head: HeadId| s.layout(s.driven()[&head].0).2;
    assert_eq!(scale_of(&s, DP2), 2.0);

    s.app.kms.set_edid(HDMI.0, edid("DP-2"));
    s.plug(DP2, false);
    s.plug(HDMI, true);
    s.until_driven(&mut client, HDMI, true);
    assert!(s.driven().contains_key(&DP2), "DP-2 has not gone yet");
    assert_eq!(
        scale_of(&s, HDMI),
        1.5,
        "the profile's, while two heads show it"
    );
    s.until_driven(&mut client, DP2, false);

    assert_eq!(scale_of(&s, HDMI), 2.0, "the change followed the monitor");
    let written = std::fs::read_to_string(dir.path().join("outputs.toml")).expect("the file");
    assert_eq!(written, OUTPUTS_TOML, "nothing is saved");
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// m2-plan O4: a head that goes lets its output go: its window moves onto the head left,
/// where it was on DP-4, remembering DP-4 as its home; the head's global is disabled, and
/// destroyed a while later. When the head comes back, it is driven where the session wants
/// it, as a new output, and the policy brings the window home.
#[test]
fn an_unplugged_head_takes_its_windows_along_and_back() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = on_desk(&dir, None);
    let (mut client, toplevel) = s.window_on_dp4();
    let dp4_output = s.driven()[&DP4].0;
    assert_eq!(s.census().count(OUTPUT_GLOBALS), 2);

    s.plug(DP4, false);
    s.until_driven(&mut client, DP4, false);

    assert!(s.app.runtime.state().output_frame(dp4_output).is_none());
    assert_eq!(s.census().count(TTY_OUTPUTS), 1);
    assert_eq!(s.census().count(OUTPUT_GLOBALS), 2, "DP-4's global lingers");
    let home = (dp4_monitor(), rect(420.0, 20.0, 64.0, 48.0));
    assert_eq!(
        s.the_window(),
        (rect(20.0, 20.0, 64.0, 48.0), Some(home.clone()))
    );
    s.until(&mut client, "the window is on DP-2", |_, c| {
        c.entered_output_names(toplevel) == ["DP-2"]
    });
    s.until(&mut client, "DP-4's global is destroyed", |s, _| {
        s.census().count(OUTPUT_GLOBALS) == 1
    });

    s.plug(DP4, true);
    s.until_driven(&mut client, DP4, true);

    let back = s.driven()[&DP4].0;
    assert_ne!(back, dp4_output, "a new output");
    assert_eq!(
        s.layout(back),
        (400, 0, 1.0, 320, 240),
        "where it is wanted"
    );
    assert_eq!(
        s.the_window(),
        (rect(420.0, 20.0, 64.0, 48.0), None),
        "home"
    );
    s.until(&mut client, "the window is on DP-4 again", |_, c| {
        c.entered_output_names(toplevel) == ["DP-4"]
    });
    assert_eq!(s.census().count(OUTPUT_GLOBALS), 2);
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// m2-plan 3.25: when every head goes, the session goes on without outputs (a frame callback
/// is still answered), and the window waits in the place of the last output; the first
/// head that comes takes it, and the policy brings it home when its own comes back.
#[test]
fn without_heads_the_session_goes_on_and_the_next_head_takes_the_windows() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = on_desk(&dir, None);
    let (mut client, toplevel) = s.window_on_dp4();
    let home = (dp4_monitor(), rect(420.0, 20.0, 64.0, 48.0));

    s.plug(DP2, false);
    s.plug(DP4, false);
    s.until(&mut client, "every head is let go", |s, _| {
        s.driven().is_empty()
    });

    assert_eq!(s.census().count(TTY_OUTPUTS), 0);
    assert_eq!(
        s.the_window(),
        (rect(420.0, 20.0, 64.0, 48.0), Some(home.clone())),
        "it waits where it was"
    );
    client.request_frame(toplevel).expect("a frame request");
    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a buffer commit");
    s.until(&mut client, "the frame callback is answered", |_, c| {
        c.frames_done(toplevel) == 1
    });

    s.plug(DP2, true);
    s.until_driven(&mut client, DP2, true);
    assert_eq!(
        s.the_window(),
        (rect(20.0, 20.0, 64.0, 48.0), Some(home)),
        "on DP-2, where it was on DP-4"
    );
    s.until(&mut client, "the window is on DP-2", |_, c| {
        c.entered_output_names(toplevel) == ["DP-2"]
    });

    s.plug(DP4, true);
    s.until_driven(&mut client, DP4, true);
    assert_eq!(
        s.the_window(),
        (rect(420.0, 20.0, 64.0, 48.0), None),
        "home"
    );
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// m2-plan 3.25: the disconnect of a head that is powered off is held (DP deep sleep looks
/// unplugged); powered on again, it settles. The head is powered as kokectl powers it (O5,
/// through what the app wants of it).
#[test]
fn a_powered_off_heads_disconnect_waits_until_it_is_powered_on() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = on_desk(&dir, None);
    let (mut client, _) = s.window_on_dp4();
    let power = |s: &mut Session, on| {
        let output = OutputSelector::Named("DP-4".into());
        let response = ipc::answer(&mut s.app, Request::OutputPower { output, on });
        assert_eq!(response, Response::Ok(Value::Null));
    };
    power(&mut s, false);
    assert!(!s.app.head_on(DP4));

    s.plug(DP4, false);
    s.run_with(&mut client, Duration::from_millis(300));
    assert!(s.driven().contains_key(&DP4), "held");
    assert_eq!(s.the_window().1, None);

    power(&mut s, true);
    s.until_driven(&mut client, DP4, false);
    assert!(s.the_window().1.is_some(), "the window moved off DP-4");
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// An activation reads the connectors again: a head unplugged while another VT was shown
/// (no event reached the session) is let go.
#[test]
fn an_activation_reads_the_connectors_again() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = on_desk(&dir, None);
    let mut client = s.connect();

    s.pause();
    s.app.kms.set_connected(DP4.0, false);
    s.activate();

    s.until_driven(&mut client, DP4, false);
    assert_eq!(s.driven().keys().copied().collect::<Vec<_>>(), [DP2]);
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// m2-plan 3.25 with 3.21: a monitor swapped on DP-4 while another VT is shown (DP-4 reports
/// an EDID now) is another monitor: after the activation DP-4 is made anew, once, as a new
/// output whose global replaces the old one's (a client sees one more come), and DP-2 keeps
/// its output. (A round trip whose connectors only list other modes keeps every output:
/// `gpu_tests::heads`.)
#[test]
fn a_monitor_swapped_while_another_vt_is_shown_is_replaced_once() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = on_desk(&dir, None);
    let mut client = s.connect();
    let driven = s.driven();
    let announced = client.announced_globals("wl_output");
    s.journal.take();

    s.pause();
    s.app.kms.set_edid(DP4.0, edid("DP-4"));
    s.udev.connectors_changed();
    s.iterate(Some(&mut client));
    s.activate();
    s.until(&mut client, "DP-4 shows another output", |s, _| {
        s.driven()
            .get(&DP4)
            .is_some_and(|(id, _)| *id != driven[&DP4].0)
    });
    s.until(
        &mut client,
        "the old output's global is destroyed",
        |s, _| s.census().count(OUTPUT_GLOBALS) == 2,
    );
    s.run_with(&mut client, Duration::from_millis(300));

    assert_eq!(s.driven()[&DP2], driven[&DP2], "DP-2 keeps its output");
    let made: Vec<u32> = s
        .journal
        .take()
        .iter()
        .filter_map(|e| match e {
            TtyEntry::CreateChain { connector, .. } => Some(*connector),
            _ => None,
        })
        .collect();
    assert_eq!(made, [DP4.0], "DP-4 is made anew, once");
    assert_eq!(client.announced_globals("wl_output"), announced + 1);
    let dp4 = s.app.configured.heads().iter().find(|h| h.id == DP4);
    assert!(
        dp4.is_some_and(|h| !h.identity.make.is_empty()),
        "DP-4 shows the monitor of its EDID: {dp4:?}"
    );
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// B3-07: a monitor plugged into DP-4 where another was is driven in its own preferred
/// mode. The kernel's hot-plug detection reads the new monitor's EDID, but the connector
/// keeps listing the modes of the monitor before until the DRM master probes it
/// (`FakeKms::set_monitor`): DP-4 is probed because it shows another monitor, and is made
/// anew in a mode of the new one.
#[test]
fn a_monitor_plugged_where_another_was_is_driven_in_its_own_modes() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = on_desk(&dir, None);
    let mut client = s.connect();
    let before = s.driven()[&DP4].0;
    let theirs = mode_facts(400, 300, 60_000, true);

    s.app.kms.set_monitor(
        DP4.0,
        edid("DP-4"),
        vec![mode_facts(320, 240, 75_000, false), theirs],
    );
    s.udev.connectors_changed();
    s.until(&mut client, "DP-4 shows another output", |s, _| {
        s.driven().get(&DP4).is_some_and(|(id, _)| *id != before)
    });

    let dp4 = s
        .app
        .kms
        .driven()
        .into_values()
        .find(|d| d.connector == DP4.0)
        .expect("DP-4 is driven");
    assert_eq!(
        (dp4.drive.mode.size, dp4.drive.mode.refresh_mhz),
        (Size::new(400, 300).expect("a size"), 60_000),
        "the new monitor's preferred mode, not the 320x240 of the monitor before"
    );
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// B3-07 while another VT is shown: the scan of the hotplug event reads DP-4 with the new
/// monitor's EDID and the old modes, and cannot probe it (the session is not the DRM master;
/// another client's probe only reads), nor does it remember that monitor: the activation's
/// scan sees another monitor there, probes DP-4, and DP-4 is driven in its own mode.
#[test]
fn a_monitor_plugged_while_another_vt_is_shown_is_driven_in_its_own_modes() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = on_desk(&dir, None);
    let mut client = s.connect();
    let before = s.driven()[&DP4].0;
    let theirs = mode_facts(400, 300, 60_000, true);

    s.pause();
    s.app.kms.set_monitor(DP4.0, edid("DP-4"), vec![theirs]);
    s.udev.connectors_changed();
    s.iterate(Some(&mut client));
    s.activate();
    s.until(&mut client, "DP-4 shows another output", |s, _| {
        s.driven().get(&DP4).is_some_and(|(id, _)| *id != before)
    });

    let dp4 = s
        .app
        .kms
        .driven()
        .into_values()
        .find(|d| d.connector == DP4.0)
        .expect("DP-4 is driven");
    assert_eq!(
        (dp4.drive.mode.size, dp4.drive.mode.refresh_mhz),
        (Size::new(400, 300).expect("a size"), 60_000),
        "the new monitor's mode, not the 320x240 of the monitor before"
    );
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// A head unplugged while another VT is shown (the device says so, and the change holds
/// long enough) is not let go while the session is paused: KMS is not this session's to
/// touch then. The change waits, and is carried out once the session is active again.
#[test]
fn a_hotplug_while_paused_waits_for_the_activation() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let quick = Settle {
        connect: Duration::from_millis(100),
        disconnect: Duration::from_millis(100),
    };
    let mut s = on_desk(&dir, Some(quick));
    let (mut client, _) = s.window_on_dp4();
    s.until_no_flip_pending("the window is shown");
    s.pause();

    s.plug(DP4, false);
    s.run_with(&mut client, Duration::from_millis(400));

    assert!(
        s.driven().contains_key(&DP4),
        "DP-4 waits for the activation"
    );
    assert_eq!(s.the_window().1, None, "the window stays on DP-4");
    s.activate();
    s.until_driven(&mut client, DP4, false);
    assert_eq!(s.driven().keys().copied().collect::<Vec<_>>(), [DP2]);
    assert!(s.the_window().1.is_some(), "the window moved off DP-4");
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// m2-plan O4, O7: a hundred times DP-4 goes and comes back, its window with it, and the
/// census is then as it was before (the outputs, their globals, the chains and their
/// buffers, the renderer's targets). Each replug is timed until DP-4 is driven again and
/// the window is home (the resume test frame, `testkit::resume_cycles`).
#[test]
fn a_hundred_unplug_cycles_leave_the_census_at_baseline() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = on_desk(&dir, None);
    let (mut client, _) = s.window_on_dp4();
    s.until_no_flip_pending("the window is shown");
    let baseline = s.app.settled_census();
    s.unplug_dp4(&mut client);
    s.replug_dp4(&mut client);
    s.until(
        &mut client,
        "the global of the first cycle's head is destroyed",
        |s, _| s.census().count(OUTPUT_GLOBALS) == 2,
    );
    s.until_no_flip_pending("the first cycle's frames are flipped");
    let mut cycles = ResumeCycles::new("hotplugs", MonotonicClock, s.app.settled_census());

    for _ in 0..CYCLES {
        s.unplug_dp4(&mut client);
        cycles.resume(|| s.replug_dp4(&mut client));
    }
    s.until(
        &mut client,
        "the globals of the heads let go are destroyed",
        |s, _| s.census().count(OUTPUT_GLOBALS) == 2,
    );
    s.until_no_flip_pending("the frames are flipped");
    let after = s.app.settled_census();

    cycles.finish(&after);
    assert_census_eq!(baseline, after);
    assert_eq!(s.the_window(), (rect(420.0, 20.0, 64.0, 48.0), None));
    s.end();
}

/// m2-plan 3.27 with 3.25 (O6, O4): a monitor unplugged while the machine slept (no event
/// reached the session) is let go after the wake, which reads the connectors again.
#[test]
fn a_head_unplugged_while_the_machine_slept_is_let_go_after_the_wake() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let sleep = FakeSleep::default();
    let quick = Settle {
        connect: Duration::from_millis(100),
        disconnect: Duration::from_millis(100),
    };
    let mut s = on_sleeping_desk(&dir, Some(quick), sleep.clone());
    let mut client = s.connect();
    s.iterate(Some(&mut client));

    s.app.kms.set_connected(DP4.0, false);
    sleep.sleep(Duration::from_secs(20));

    s.until_driven(&mut client, DP4, false);
    assert_eq!(s.driven().keys().copied().collect::<Vec<_>>(), [DP2]);
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// m2-plan O4 with O2b: the heads are laid out as the session wants them whenever one comes
/// or goes. HDMI-A-2 (no profile) comes right of DP-4; when DP-4, between the two, goes,
/// HDMI-A-2 moves next to DP-2 (no gap: the pointer and the windows still reach it) and its
/// window moves with it; when DP-4 comes back, HDMI-A-2 makes room for it again (no
/// overlap), its window with it.
#[test]
fn the_heads_are_laid_out_again_without_gaps_or_overlaps() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = on_desk(&dir, None);
    let mut plugging = s.connect();
    s.plug(HDMI, true);
    s.until_driven(&mut plugging, HDMI, true);
    assert_eq!(
        s.rects(),
        [
            (DP2, (0, 0, 400, 240)),
            (DP4, (400, 0, 320, 240)),
            (HDMI, (720, 0, 320, 240))
        ],
        "HDMI-A-2 right of DP-4"
    );
    let (mut client, _) = s.window_on(Point::new(740.0, 20.0), "HDMI-A-2");

    s.unplug_dp4(&mut client);

    assert_eq!(
        s.rects(),
        [(DP2, (0, 0, 400, 240)), (HDMI, (400, 0, 320, 240))],
        "no gap where DP-4 was"
    );
    assert_eq!(
        s.the_window(),
        (rect(420.0, 20.0, 64.0, 48.0), None),
        "the window moves with HDMI-A-2"
    );

    s.plug(DP4, true);
    s.until_driven(&mut client, DP4, true);
    s.until(&mut client, "HDMI-A-2 makes room", |s, _| {
        s.rects().contains(&(HDMI, (720, 0, 320, 240)))
    });

    assert_eq!(
        s.rects(),
        [
            (DP2, (0, 0, 400, 240)),
            (DP4, (400, 0, 320, 240)),
            (HDMI, (720, 0, 320, 240))
        ],
        "no overlap"
    );
    assert_eq!(s.the_window(), (rect(740.0, 20.0, 64.0, 48.0), None));
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// A session on [`desk`] with [`OUTPUTS_TOML`] in its configuration directory `dir`, its
/// first frames flipped and its journal taken, whose chains for HDMI-A-2 fail their draws with
/// `failure` while the flag it returns holds (it starts set).
fn on_desk_failing_hdmi(
    dir: &tempfile::TempDir,
    failure: DrawFailure,
) -> (Session, Rc<Cell<bool>>) {
    std::fs::write(dir.path().join("outputs.toml"), OUTPUTS_TOML).expect("written");
    let path = dir.path().to_str().expect("a UTF-8 path");
    let cfg = super::config(&["--config-dir", path]);
    let journal = crate::testkit::tty_journal::TtyJournal::new();
    let (mut parts, validation) = super::parts_on(
        &cfg,
        super::LIMITS,
        &journal,
        crate::testkit::tty_journal::DeviceState::new(),
        desk(),
    );
    let fails = Rc::new(Cell::new(true));
    let failing = Rc::clone(&fails);
    parts.chains = super::chains_then(parts.chains, move |connector, mut chain| {
        if connector == HDMI.0 && failing.get() {
            chain.fail_draws(Some(failure));
        }
        Ok(chain)
    });
    let mut s = Session::from_parts(&cfg, parts, journal, validation);
    s.until_no_flip_pending("the first frames are flipped");
    s.journal.take();
    (s, fails)
}

/// H1-5 (a) (judgment-log J-11490; W9): HDMI-A-2 is plugged in while kokeWM is out of fds:
/// its first frames fail to render for want of fds (EMFILE), so it stays off but wanted, not
/// asked for again with implicit modifiers, and its configuration is tried again each second
/// without a hotplug or a request; once fds are let go, the next try drives it where the
/// session wants it. The run is told once (a WARN), each refusal after its first at DEBUG,
/// and no KMS refusal is told.
#[test]
fn a_head_plugged_in_while_fds_run_out_is_driven_once_they_come_back() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let (mut s, out_of_fds) = on_desk_failing_hdmi(&dir, DrawFailure::OutOfFds);
    let hdmi_chains = |s: &Session| {
        s.journal
            .entries()
            .iter()
            .filter(
                |e| matches!(e, TtyEntry::CreateChain { connector, .. } if *connector == HDMI.0),
            )
            .count()
    };

    let ((), log) = capture(|| {
        s.plug(HDMI, true);
        s.until_app("HDMI-A-2 was tried three times", |s| hdmi_chains(s) >= 3);
        assert!(!s.driven().contains_key(&HDMI), "HDMI-A-2 is off");
        assert!(
            s.app.desired.get(HDMI).is_some_and(|o| o.enabled),
            "the app still wants HDMI-A-2"
        );
        assert!(s.app.fd_retry_timer.is_armed(), "it is tried again");
        out_of_fds.set(false);
        s.until_app("HDMI-A-2 is driven", |s| s.driven().contains_key(&HDMI));
    });

    assert_eq!(
        s.rects(),
        [
            (DP2, (0, 0, 400, 240)),
            (DP4, (400, 0, 320, 240)),
            (HDMI, (720, 0, 320, 240))
        ],
        "HDMI-A-2 right of DP-4"
    );
    let implicit = s.journal.entries().into_iter().any(|e| {
        matches!(e, TtyEntry::CreateChain { connector, implicit: true, .. }
            if connector == HDMI.0)
    });
    assert!(!implicit, "no implicit modifiers asked for");
    let told = log.lines(super::super::fd_retry::FD_REFUSED);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].level, Level::WARN);
    let again = log.lines(super::super::fd_retry::FD_REFUSED_AGAIN);
    assert!(again.len() >= 2, "{again:?}");
    assert!(again.iter().all(|line| line.level == Level::DEBUG));
    for warned in [
        "the head cannot be driven; it stays off",
        "KMS refused a head; driving the heads as they were",
        "KMS refused the head; asking again with implicit modifiers",
    ] {
        assert!(log.lines(warned).is_empty(), "{warned}: {log:?}");
    }
    assert_eq!(
        super::one_line(&log, super::super::fd_retry::FD_RETRY_ENDED).level,
        Level::INFO
    );
    assert!(!s.app.fd_retry_timer.is_armed(), "nothing is tried again");
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// HDMI-A-2 is plugged in while every submission slot of the GPU is in flight: as for want of
/// fds, no refusal of KMS is told, it is not asked for again with implicit modifiers, and a
/// later try lights it once the GPU has room.
#[test]
fn a_head_plugged_in_while_the_gpu_is_busy_is_driven_once_it_has_room() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let (mut s, busy) = on_desk_failing_hdmi(&dir, DrawFailure::GpuBusy);

    let ((), log) = capture(|| {
        s.plug(HDMI, true);
        s.until_app("HDMI-A-2 found the GPU busy", |s| {
            s.app.fd_retry_timer.is_armed()
        });
        assert!(!s.driven().contains_key(&HDMI), "HDMI-A-2 is off");
        busy.set(false);
        s.until_app("HDMI-A-2 is driven", |s| s.driven().contains_key(&HDMI));
    });

    let implicit = s.journal.entries().into_iter().any(|e| {
        matches!(e, TtyEntry::CreateChain { connector, implicit: true, .. }
            if connector == HDMI.0)
    });
    assert!(!implicit, "no implicit modifiers asked for");
    for warned in [
        "the head cannot be driven; it stays off",
        "KMS refused a head; driving the heads as they were",
    ] {
        assert!(log.lines(warned).is_empty(), "{warned}: {log:?}");
    }
    assert!(!s.app.fd_retry_timer.is_armed(), "nothing is tried again");
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// W9#2: HDMI-A-2 is plugged in while kokeWM is out of fds: each try stages its output for
/// the first frame and discards it when that fails, so the policy is not told of an output on
/// HDMI-A-2 (no window goes home onto it and back); once fds are let go and it is lit, the
/// policy is told of it.
#[test]
fn the_policy_is_told_of_a_head_refused_for_want_of_fds_only_once_it_is_lit() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let (mut s, out_of_fds) = on_desk_failing_hdmi(&dir, DrawFailure::OutOfFds);
    let hdmi_chains = |s: &Session| {
        s.journal
            .entries()
            .iter()
            .filter(
                |e| matches!(e, TtyEntry::CreateChain { connector, .. } if *connector == HDMI.0),
            )
            .count()
    };
    let hdmi_told = |s: &Session, since: usize| {
        s.app.runtime.state().policy_events()[since..]
            .iter()
            .filter(|event| {
                matches!(event, contract::Event::OutputsChanged(outputs)
                    if outputs.iter().any(|o| o.identity.connector == "HDMI-A-2"))
            })
            .count()
    };
    let told = s.app.runtime.state().policy_events().len();

    s.plug(HDMI, true);
    s.until_app("HDMI-A-2 was tried three times", |s| hdmi_chains(s) >= 3);
    assert!(!s.driven().contains_key(&HDMI), "HDMI-A-2 is off");
    assert_eq!(hdmi_told(&s, told), 0, "not told while it is not lit");
    out_of_fds.set(false);
    s.until_app("HDMI-A-2 is driven", |s| s.driven().contains_key(&HDMI));

    assert!(hdmi_told(&s, told) >= 1, "told once it is lit");
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// W10 T1 (judgment-log J-12128 (1)): HDMI-A-2 is plugged in while kokeWM is out of fds and
/// stays off; kokectl then changes DP-4's scale, which keeps HDMI-A-2 off as any refused head
/// (`refused_kept_off`) while the app still wants it: the run of retries goes on with the new
/// configuration, and once fds are let go its next try drives HDMI-A-2 as the app wants it,
/// DP-4 at its new scale. The run is told once (a WARN), and no head is told as one that
/// cannot be driven.
#[test]
fn a_head_refused_for_want_of_fds_is_driven_after_another_outputs_change() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let (mut s, out_of_fds) = on_desk_failing_hdmi(&dir, DrawFailure::OutOfFds);
    let two = Scale120::from_wire(240).expect("2");
    let scaled = OutputChange {
        output: "DP-4".into(),
        settings: OutputSettings {
            scale: Some(two),
            ..OutputSettings::default()
        },
        save: false,
    };

    let ((), log) = capture(|| {
        s.plug(HDMI, true);
        s.until_app("HDMI-A-2 was refused for want of fds", |s| {
            s.app.fd_retry_timer.is_armed()
        });
        s.app.change_output(&scaled).expect("DP-4's scale changes");
        assert!(
            !s.driven().contains_key(&HDMI),
            "the change keeps HDMI-A-2 off"
        );
        assert!(
            s.app.desired.get(HDMI).is_some_and(|o| o.enabled),
            "the app still wants HDMI-A-2"
        );
        out_of_fds.set(false);
        s.until_app("HDMI-A-2 is driven", |s| s.driven().contains_key(&HDMI));
    });

    assert_eq!(
        s.app.shown.get(DP4).map(|o| o.scale),
        Some(two),
        "DP-4 at its new scale"
    );
    assert_eq!(
        s.app.shown.get(HDMI),
        s.app.desired.get(HDMI),
        "HDMI-A-2 shown as the app wants it"
    );
    let told = log.lines(super::super::fd_retry::FD_REFUSED);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].level, Level::WARN);
    assert!(
        log.lines("the head cannot be driven; it stays off")
            .is_empty(),
        "{log:?}"
    );
    assert_eq!(
        super::one_line(&log, super::super::fd_retry::FD_RETRY_ENDED).level,
        Level::INFO
    );
    assert!(!s.app.fd_retry_timer.is_armed(), "nothing is tried again");
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}
