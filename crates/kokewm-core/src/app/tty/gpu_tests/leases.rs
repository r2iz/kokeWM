// SPDX-License-Identifier: GPL-3.0-or-later
//! ADR-044: the session with a VR headset plugged in, and with a monitor `[lease] connectors`
//! lists, through the fake udev and the fake KMS device: neither is a head while it is set
//! aside, a client leases it, the lease ends with the pause, and a monitor no CRTC was left
//! for is driven once the lease is over. KMS busy with the lessee's modeset refuses no head.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use koke_gpu::testing::GpuSlot;
use smithay::reexports::rustix::io::Errno;

use super::Session;
use super::heads::{edid, small};
use crate::app::present_failures::MAX_OTHER_FAILURES;
use crate::app::tty::outputs::HeadFacts;
use crate::backend::tty::lease::LeaseKms as _;
use crate::output::configure::HeadId;
use crate::output::hotplug::Settle;
use crate::testkit::client::{
    ClientLease, ClientLeaseConnector, LeaseAnswer, ShmContents, TestClient,
};
use crate::testkit::fake_scanout::CommitFailure;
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
    on_busy(dir, config, heads, &Rc::default())
}

/// [`on`], where KMS is busy (EBUSY) for the first frame of each of the next `busy` chains of
/// HDMI-A-2.
fn on_busy(
    dir: &tempfile::TempDir,
    config: &str,
    heads: Vec<HeadFacts>,
    busy: &Rc<Cell<usize>>,
) -> Session {
    std::fs::write(dir.path().join("config.toml"), config).expect("written");
    let path = dir.path().to_str().expect("a UTF-8 path");
    let cfg = super::config(&["--config-dir", path]);
    let journal = TtyJournal::new();
    let (mut parts, validation) =
        super::parts_on(&cfg, super::LIMITS, &journal, DeviceState::new(), heads);
    parts.hotplug.settle = QUICK;
    let busy = Rc::clone(busy);
    parts.chains = super::chains_then(parts.chains, move |connector, mut chain| {
        if connector == HDMI.0 && busy.get() > 0 {
            busy.set(busy.get() - 1);
            chain.fail_next_queue(CommitFailure::Errno(Errno::BUSY));
        }
        Ok(chain)
    });
    let mut s = Session::from_parts(&cfg, parts, journal, validation);
    s.until_no_flip_pending("the first frames are flipped");
    s
}

impl Session {
    fn heads_driven(&self) -> Vec<HeadId> {
        self.app.heads.ids()
    }

    /// `client` leases the connector it was, or is still to be, offered as `at`.
    pub(super) fn leases(&mut self, client: &mut TestClient, at: usize) -> ClientLease {
        self.until(client, "the connector is offered", |_, c| {
            c.lease_offers() > at
        });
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

    s.app.kms.lose_master();
    s.pause();
    s.until(&mut client, "the lease is over", |_, c| {
        c.lease_answers(lease) == [LeaseAnswer::Granted, LeaseAnswer::Finished]
    });
    assert_eq!(
        s.app.kms.leased_crtcs(),
        leased,
        "not without the DRM master"
    );
    // Not the DRM master yet: the lease is revoked by the reset that retries.
    s.app.kms.fail_next_activations(1);
    s.journal.take();
    s.activate();
    s.until(&mut client, "the lease is taken back", |s, _| {
        s.app.kms.leased_crtcs().is_empty()
    });
    assert!(s.app.kms.lit_by_lessees().is_empty());
    let journal = s.journal.take();
    let at = |wanted: fn(&TtyEntry) -> bool| journal.iter().position(wanted);
    let reset = at(|e| matches!(e, TtyEntry::KmsReset));
    let revoked = at(|e| matches!(e, TtyEntry::RevokeLease { .. }));
    let ended = at(|e| matches!(e, TtyEntry::EndLease { refused: false, .. }));
    assert!(
        reset.is_some() && reset < revoked && revoked < ended,
        "{journal:?}"
    );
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

/// `facts` of a connector only one CRTC, the same for all of them, can drive.
fn on_one_crtc(mut facts: HeadFacts) -> HeadFacts {
    facts.connector.possible_crtcs = vec![CRTCS[1]];
    facts.connector.current_crtc = None;
    facts
}

#[test]
fn a_monitor_no_crtc_was_left_for_is_driven_after_the_lease() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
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

/// DP-2 stays off after the idleness, and holds the only CRTC a lessee left: HDMI-A-2 takes it over,
/// until something changes. The lessee keeps its own.
#[test]
fn a_monitor_takes_the_last_crtc_from_one_that_stays_off() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let of = |mut facts: HeadFacts, crtcs: &[u32]| {
        facts.connector.possible_crtcs = crtcs.to_vec();
        facts.connector.current_crtc = None;
        facts
    };
    let both = &CRTCS[..2];
    let heads = vec![
        of(hdmi(false), both),
        of(dp2(), both),
        of(headset(), &CRTCS[1..2]),
    ];
    let mut s = on(&dir, "", heads);
    let mut client = s.connect();
    let lease = s.leases(&mut client, 0);
    assert_eq!(client.lease_answers(lease), [LeaseAnswer::Granted]);
    let leased = s.app.kms.leased_crtcs();
    s.app.kms.set_connected(HDMI.0, true);
    s.udev.connectors_changed();
    s.until(&mut client, "HDMI-A-2 is a head without a CRTC", |s, _| {
        s.app.configured.heads().iter().any(|h| h.id == HDMI)
    });
    assert_eq!(s.heads_driven(), [DP2]);

    s.app.runtime.state_mut().dpms_idle();
    s.until(&mut client, "DP-2 is off", |s, _| s.heads_on().is_empty());
    let h = s.app.heads.get_mut(DP2).expect("a head");
    let chain = h.output.presenter_mut().chain_mut().inner_mut();
    chain.fail_next_resumes(u32::MAX);
    s.app.runtime.state_mut().user_activity();
    s.until(&mut client, "HDMI-A-2 is on", |s, _| s.heads_on() == [HDMI]);
    assert_eq!(s.app.kms.leased_crtcs(), leased);
    assert_eq!(client.lease_answers(lease), [LeaseAnswer::Granted]);

    // What is wanted of both is what it was: the pause ends the lease, and there is a CRTC for each.
    s.pause();
    s.iterate(Some(&mut client));
    s.activate();
    s.until(&mut client, "both are on", |s, _| {
        [DP2, HDMI].iter().all(|head| s.heads_on().contains(head))
    });
    s.end();
}

/// `outputs.toml` is read again while the CRTC of the monitor it turns on is leased: the reload is
/// refused, and carried out once the lease is over.
#[test]
fn a_monitor_turned_on_during_a_lease_is_driven_after_it() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let outputs = dir.path().join("outputs.toml");
    let hdmi_enabled = |enabled: bool| {
        let matched = "[[output]]\nmatch = { connector = \"HDMI-A-2\" }\n";
        std::fs::write(&outputs, format!("{matched}enabled = {enabled}\n")).expect("written");
    };
    hdmi_enabled(false);
    let heads = vec![on_one_crtc(hdmi(true)), dp2(), on_one_crtc(headset())];
    let mut s = on(&dir, "", heads);
    assert_eq!(s.heads_driven(), [DP2]);
    let mut client = s.connect();
    let lease = s.leases(&mut client, 0);
    assert_eq!(client.lease_answers(lease), [LeaseAnswer::Granted]);

    hdmi_enabled(true);
    s.app.runtime.state_mut().reload_config().expect("reloaded");
    s.until(&mut client, "the reload waits", |s, _| {
        s.app.reload_waits_for_lease
    });
    assert_eq!(s.heads_driven(), [DP2]);

    client.destroy_lease(lease);
    s.until(&mut client, "HDMI-A-2 is driven", |s, _| {
        s.heads_driven().contains(&HDMI)
    });
    assert!(!s.app.reload_waits_for_lease);
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// A lessee's modeset that takes in the desktop's CRTC refuses more frames in a row than end the
/// session without a lease.
#[test]
fn a_lessees_modeset_that_keeps_kms_busy_does_not_end_the_session() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = on(&dir, "", vec![dp2(), headset()]);
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    let lease = s.leases(&mut client, 0);
    assert_eq!(client.lease_answers(lease), [LeaseAnswer::Granted]);

    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a commit");
    let refusals = usize::try_from(MAX_OTHER_FAILURES).expect("a small limit") + 1;
    s.fail_queues(&mut client, CommitFailure::Errno(Errno::BUSY), refusals);
    assert!(!s.app.stop.is_stopping(), "{:?}", s.app.stop.reason());
    let queued = s.queued();
    s.until(&mut client, "a frame is queued", |s, _| s.queued() > queued);
    s.end();
}

/// The first frame of a monitor plugged in finds KMS busy. While a part of the device is leased
/// that is the lessee's modeset, and the monitor is lit by a later try; without a lease it is a
/// refusal, as any other of KMS.
#[test]
fn a_head_whose_first_frame_finds_kms_busy_is_lit_later_only_during_a_lease() {
    let _slot = GpuSlot::acquire();
    for leased in [true, false] {
        let dir = tempfile::tempdir().expect("a directory");
        let busy = Rc::new(Cell::new(if leased { 2 } else { usize::MAX }));
        let mut s = on_busy(&dir, "", vec![hdmi(false), dp2(), headset()], &busy);
        let mut client = s.connect();
        if leased {
            let lease = s.leases(&mut client, 0);
            assert_eq!(client.lease_answers(lease), [LeaseAnswer::Granted]);
        }
        s.journal.take();

        s.app.kms.set_connected(HDMI.0, true);
        s.udev.connectors_changed();
        let asked_implicitly = |s: &Session| {
            s.journal.entries().iter().any(|e| {
                matches!(e, TtyEntry::CreateChain { connector, implicit: true, .. }
                    if *connector == HDMI.0)
            })
        };
        if leased {
            s.until(&mut client, "HDMI-A-2 is lit", |s, _| {
                s.heads_driven().contains(&HDMI)
            });
            assert_eq!(busy.get(), 0, "two tries found KMS busy");
            assert!(!asked_implicitly(&s), "KMS did not refuse it");
        } else {
            s.until(&mut client, "HDMI-A-2 is refused", |s, _| {
                asked_implicitly(s)
            });
            assert_eq!(s.heads_driven(), [DP2]);
        }
        assert!(!s.app.fd_retry_timer.is_armed(), "leased {leased}");
        assert!(!s.app.stop.is_stopping(), "{:?}", s.app.stop.reason());
        s.until_no_flip_pending("the frames are flipped");
        s.end();
    }
}
