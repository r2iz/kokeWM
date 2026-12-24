// SPDX-License-Identifier: GPL-3.0-or-later
//! ADR-044: the session with a VR headset plugged in, and with a monitor `[lease] connectors`
//! lists, through the fake udev and the fake KMS device: neither is a head while it is set
//! aside, a client leases it, the lease ends with the pause, and a monitor no CRTC was left
//! for is driven once the lease is over.

use std::time::Duration;

use koke_gpu::testing::GpuSlot;

use super::Session;
use super::heads::{edid, small};
use crate::app::tty::outputs::HeadFacts;
use crate::backend::tty::lease::LeaseKms as _;
use crate::output::configure::HeadId;
use crate::output::hotplug::Settle;
use crate::testkit::client::{ClientLease, ClientLeaseConnector, LeaseAnswer, TestClient};
use crate::testkit::fake_tty::{CRTCS, dp2_connector, dp4_connector, hdmi_a2_connector};
use crate::testkit::tty_journal::{DeviceState, TtyEntry, TtyJournal};

const HDMI: HeadId = HeadId(548);
const DP2: HeadId = HeadId(521);
const DP4: HeadId = HeadId(535);
const GLOBAL: &str = "wp_drm_lease_device_v1";

const QUICK: Settle = Settle {
    connect: Duration::from_millis(50),
    disconnect: Duration::from_millis(50),
};

fn dp2() -> HeadFacts {
    HeadFacts::read(small(dp2_connector(), 600, 360), Some(&edid("DP-2")))
}

fn hdmi(connected: bool) -> HeadFacts {
    let mut connector = small(hdmi_a2_connector(), 320, 240);
    connector.connected = connected;
    HeadFacts::read(connector, None)
}

fn headset() -> HeadFacts {
    let mut connector = small(dp4_connector(), 320, 240);
    connector.non_desktop = true;
    HeadFacts::read(connector, None)
}

/// A session on `heads` with `config` as the `config.toml` of its directory `dir`.
fn on(dir: &tempfile::TempDir, config: &str, heads: Vec<HeadFacts>) -> Session {
    std::fs::write(dir.path().join("config.toml"), config).expect("written");
    let path = dir.path().to_str().expect("a UTF-8 path");
    let cfg = super::config(&["--config-dir", path]);
    let journal = TtyJournal::new();
    let (mut parts, validation) =
        super::parts_on(&cfg, super::LIMITS, &journal, DeviceState::new(), heads);
    parts.hotplug.settle = QUICK;
    let mut s = Session::from_parts(&cfg, parts, journal, validation);
    s.until_no_flip_pending("the first frames are flipped");
    s
}

impl Session {
    fn heads_driven(&self) -> Vec<HeadId> {
        self.app.heads.ids()
    }

    /// `client` leases the connector it was offered as `at`.
    fn leases(&mut self, client: &mut TestClient, at: usize) -> ClientLease {
        let lease = client
            .ask_lease(&[ClientLeaseConnector(at)])
            .expect("a request");
        self.until(client, "the lease is answered", |_, c| {
            !c.lease_answers(lease).is_empty()
        });
        lease
    }
}

#[test]
fn a_headset_is_no_head_and_its_lease_ends_with_the_pause() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = on(&dir, "", vec![dp2(), headset()]);
    assert_eq!(s.heads_driven(), [DP2]);
    assert_eq!(s.app.configured.heads().len(), 1);
    let written = std::fs::read_to_string(dir.path().join("outputs.toml")).expect("written");
    assert_eq!(written.matches("\n[[output]]").count(), 1, "{written}");

    let mut client = s.connect();
    let lease = s.leases(&mut client, 0);
    assert_eq!(client.lease_answers(lease), [LeaseAnswer::Granted]);
    let leased = s.app.kms.leased_crtcs();
    assert_eq!(leased.len(), 1);
    assert!(s.app.heads.iter().all(|(_, h)| !leased.contains(&h.crtc)));
    s.app.kms.lessee_lights();

    s.pause();
    s.until(&mut client, "the lease is over", |_, c| {
        c.lease_answers(lease) == [LeaseAnswer::Granted, LeaseAnswer::Finished]
    });
    // Not the DRM master yet: the lease is revoked by the reset that retries.
    s.app.kms.fail_next_activations(1);
    s.activate();
    s.until(&mut client, "the lease is taken back", |s, _| {
        s.app.kms.leased_crtcs().is_empty()
    });
    assert!(s.app.kms.lit_by_lessees().is_empty());
    let again = s.leases(&mut client, 1);
    assert_eq!(client.lease_answers(again), [LeaseAnswer::Granted]);
    assert_eq!(s.heads_driven(), [DP2]);
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

#[test]
fn a_listed_monitor_leaves_the_desktop_is_leased_and_comes_back() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = on(&dir, "", vec![hdmi(true), dp2()]);
    let mut client = s.connect();
    assert_eq!(client.global_version(GLOBAL), None);

    let config = dir.path().join("config.toml");
    std::fs::write(&config, "[lease]\nconnectors = [\"HDMI-A-2\"]\n").expect("written");
    s.app.runtime.state_mut().reload_config().expect("reloaded");
    s.until(&mut client, "HDMI-A-2 left the desktop", |s, _| {
        s.heads_driven() == [DP2]
    });
    let lease = s.leases(&mut client, 0);
    assert_eq!(client.lease_answers(lease), [LeaseAnswer::Granted]);

    std::fs::write(&config, "").expect("written");
    s.app.runtime.state_mut().reload_config().expect("reloaded");
    s.until(&mut client, "HDMI-A-2 is driven again", |s, _| {
        s.heads_driven().contains(&HDMI)
    });
    assert_eq!(
        client.lease_answers(lease),
        [LeaseAnswer::Granted, LeaseAnswer::Finished]
    );
    assert!(s.app.kms.leased_crtcs().is_empty());
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

#[test]
fn a_monitor_no_crtc_was_left_for_is_driven_after_the_lease() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let on_one_crtc = |mut facts: HeadFacts| {
        facts.connector.possible_crtcs = vec![CRTCS[1]];
        facts.connector.current_crtc = None;
        facts
    };
    let heads = vec![on_one_crtc(hdmi(false)), dp2(), on_one_crtc(headset())];
    let mut s = on(&dir, "", heads);
    let mut client = s.connect();
    let lease = s.leases(&mut client, 0);
    s.app.kms.set_connected(HDMI.0, true);
    s.udev.connectors_changed();
    s.until(&mut client, "HDMI-A-2 is a head without a CRTC", |s, _| {
        s.app.configured.heads().iter().any(|h| h.id == HDMI)
    });
    assert_eq!(s.heads_driven(), [DP2]);

    client.destroy_lease(lease);
    s.until(&mut client, "HDMI-A-2 is driven", |s, _| {
        s.heads_driven().contains(&HDMI)
    });
    assert!(!s.heads_driven().contains(&DP4));
    let journal = s.journal.take();
    let end = journal
        .iter()
        .position(|e| matches!(e, TtyEntry::EndLease { refused: false, .. }));
    let lit = journal.iter().rposition(
        |e| matches!(e, TtyEntry::CreateChain { connector, .. } if *connector == HDMI.0),
    );
    assert!(end.is_some() && end < lit, "{journal:?}");
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}
