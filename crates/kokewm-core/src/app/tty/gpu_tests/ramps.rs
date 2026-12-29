// SPDX-License-Identifier: GPL-3.0-or-later
//! The gamma ramp of an output's client (wlr-gamma-control) in the TTY loop, on the fake KMS
//! device (ADR-046 decision 8): it is flipped alone, without a frame and without a modeset,
//! and what the CRTC's GAMMA_LUT holds is followed through HDR, VT switches, a power off, a
//! suspend, a lost device, mode changes, unplugged and mirroring heads, and the exit.

use std::time::Duration;

use koke_gpu::testing::{GpuSlot, inject_loss_at_submission};
use koke_ipc::{Request, Response, Value};
use koke_time::Clock as _;
use koke_timing::{ClockEvent, FrameClock as _};
use smithay::reexports::rustix::io::Errno;

use super::output_change::{DESK, DP2, DP4, mode, on};
use super::{LIMITS, MAX_WAIT, Session, since};
use crate::app::census_keys::SHELL_GAMMA_CONTROLS;
use crate::app::cli::ValidationMode;
use crate::app::clock::MonotonicClock;
use crate::app::control::BackendControl as _;
use crate::app::ipc::answer;
use crate::app::output_change::{
    HeadMode, HeadSettings, HeadWanted, HeadsBackend as _, HeadsChangeOutcome,
};
use crate::app::scanout_holds::HoldState;
use crate::app::selfcheck::ExitStatus;
use crate::app::stop::Stop;
use crate::backend::tty::color::RampCommit;
use crate::backend::tty::color::ramp::GAMMA_BLOB;
use crate::backend::tty::color::request::BlobId;
use crate::backend::tty::color::writer::CommitMode;
use crate::output::configure::{ColorOverrides, DesiredColor, Power};
use crate::output::render_state::InvalidateReason;
use crate::testkit::client::{ClientGammaControl, GammaEvent, ShmContents, TestClient};
use crate::testkit::fake_color_kms::dp2;
use crate::testkit::fake_scanout::FakePlanes;
use crate::testkit::tty_journal::TtyEntry;

pub(super) const SIZE: GammaEvent = GammaEvent::Size(dp2::GAMMA_LUT_SIZE);

/// A ramp of DP-2 written as `commit` says.
const fn written(commit: RampCommit) -> TtyEntry {
    TtyEntry::Ramp {
        connector: dp2::CONNECTOR,
        commit,
    }
}

const FLIPPED: TtyEntry = written(RampCommit::Flip);
const WITHDRAWN: TtyEntry = TtyEntry::RampWithdrawn {
    connector: dp2::CONNECTOR,
};

fn hdr() -> DesiredColor {
    DesiredColor::Hdr(ColorOverrides::default())
}

/// A table whose blue ends at `blue`, as a night light's.
fn table(blue: u16) -> Vec<u16> {
    let steps = dp2::GAMMA_LUT_SIZE;
    [u16::MAX, u16::MAX, blue]
        .into_iter()
        .flat_map(|full| {
            (0..steps).map(move |i| {
                u16::try_from(u32::from(full) * i / (steps - 1)).expect("no more than full")
            })
        })
        .collect()
}

impl Session {
    /// The blue at full of the ramp on `crtc`, as KMS holds it; `None` for the identity.
    pub(super) fn blue_on(&self, crtc: u32) -> Option<u16> {
        let kms = self.app.kms.color_kms();
        let kms = kms.borrow();
        let blob = kms.value(crtc, dp2::GAMMA_LUT).filter(|&blob| blob != 0)?;
        let bytes = kms
            .blob(BlobId(u32::try_from(blob).expect("a blob id")))
            .expect("the CRTC's blob");
        let full = &bytes[bytes.len() - 8..];
        Some(u16::from_ne_bytes([full[4], full[5]]))
    }

    /// [`Session::blue_on`] DP-2's CRTC, in a session of that head alone.
    fn blue(&self) -> Option<u16> {
        self.blue_on(dp2::CRTC)
    }

    /// A gamma control of the output `name` for `client`, told its size.
    pub(super) fn gamma_control(
        &mut self,
        client: &mut TestClient,
        name: &str,
    ) -> ClientGammaControl {
        let control = client.gamma_control(name).expect("a control");
        self.until(client, "the control is told its size", |_, c| {
            c.gamma_events(control) == [SIZE]
        });
        control
    }

    /// `client` sets a ramp whose blue ends at `blue`, which is on `crtc` before long.
    pub(super) fn set_and_show(
        &mut self,
        client: &mut TestClient,
        control: ClientGammaControl,
        blue: u16,
        crtc: u32,
    ) {
        client.set_gamma(control, &table(blue));
        self.until(client, "the ramp is on the CRTC", |s, _| {
            s.blue_on(crtc) == Some(blue)
        });
    }

    /// `client` binds the outputs it was offered, and is told of them.
    pub(super) fn learn_of_outputs(&mut self, client: &mut TestClient) {
        for _ in 0..2 {
            let token = client.sync();
            self.until(client, "the client is up to date", |_, c| {
                c.is_synced(token)
            });
        }
    }

    /// Iterates with `client` for `d` at least.
    fn run_along(&mut self, client: &mut TestClient, d: Duration) {
        let start = MonotonicClock.now();
        self.until(client, "time passes", |_, _| since(start) >= d);
    }

    /// The ramps written on their own since the journal was last taken.
    fn ramps(&self) -> Vec<TtyEntry> {
        let entries = self.journal.entries();
        entries
            .into_iter()
            .filter(|e| matches!(e, TtyEntry::Ramp { .. }))
            .collect()
    }

    /// Switches DP-2's color, and waits for the switch's end.
    fn show_in_color(&mut self, client: &mut TestClient, color: DesiredColor) {
        self.app.set_color(DP2, color).expect("DP-2 takes it");
        self.until(client, "the switch ends", |s, _| !s.head().hdr.held());
        self.settle(client);
    }
}

/// A session of DP-2 alone at rest, with a client whose ramp (blue 40000) it shows. The
/// journal is empty.
fn warmed() -> (Session, TestClient, ClientGammaControl) {
    let mut s = Session::start(&[]);
    let (client, control) = warm(&mut s);
    (s, client, control)
}

fn warm(s: &mut Session) -> (TestClient, ClientGammaControl) {
    s.first_frame_alone();
    let mut client = s.connect();
    s.settle(&mut client);
    let name = s.head().name.clone();
    let control = s.gamma_control(&mut client, &name);
    s.set_and_show(&mut client, control, 40_000, dp2::CRTC);
    s.settle(&mut client);
    s.journal.take();
    (client, control)
}

/// Decision 5: on an output at rest a ramp is one flip of GAMMA_LUT alone. Nothing is drawn
/// or committed on the planes, KMS is not allowed a modeset, and nothing follows.
#[test]
fn a_ramp_is_flipped_alone_on_an_output_at_rest() {
    let _slot = GpuSlot::acquire();
    let (mut s, mut client, control) = warmed();
    let commits = s.app.kms.color_kms().borrow().commits().len();

    s.set_and_show(&mut client, control, 30_000, dp2::CRTC);
    assert!(s.flip_pending(), "its flip is waited for");
    s.settle(&mut client);
    s.run_along(&mut client, Duration::from_millis(100));

    assert_eq!(s.journal.take(), [FLIPPED]);
    let kms = s.app.kms.color_kms();
    let kms = kms.borrow();
    let [(CommitMode::Flip, writes)] = &kms.commits()[commits..] else {
        panic!("one flip: {:?}", &kms.commits()[commits..]);
    };
    let [write] = &writes[..] else {
        panic!("GAMMA_LUT alone: {writes:?}");
    };
    assert_eq!((write.object, write.property), (dp2::CRTC, dp2::GAMMA_LUT));
    assert_eq!(client.gamma_events(control), [SIZE]);
    drop(kms);
    s.end();
}

/// Decision 5: a client that sets ramps faster than they can be told apart costs a flip
/// each 50 ms at most, and the last ramp is the one that stays. An equal ramp costs none.
#[test]
fn a_flood_of_ramps_costs_few_flips_and_ends_on_the_last() {
    let _slot = GpuSlot::acquire();
    let (mut s, mut client, control) = warmed();
    let started = MonotonicClock.now();

    for step in 0..60 {
        client.set_gamma(control, &table(30_000 - step));
        s.iterate(Some(&mut client));
    }
    s.until(&mut client, "the last ramp shows", |s, _| {
        s.blue() == Some(29_941)
    });

    let most = since(started).as_millis() / 50 + 1;
    let flips = s.ramps().len();
    assert!(flips as u128 <= most, "{flips} flips, {most} at most");
    s.settle(&mut client);
    s.journal.take();
    client.set_gamma(control, &table(29_941));
    s.run_along(&mut client, Duration::from_millis(150));
    assert_eq!(s.journal.take(), [], "the same ramp again");
    s.end();
}

/// Decision 5: the frames of an output that draws all the time are not kept back by a fade,
/// and neither is the fade by them.
#[test]
fn a_fade_and_a_busy_output_both_go_on() {
    let _slot = GpuSlot::acquire();
    let (mut s, mut client, control) = warmed();
    let toplevel = s.map_window(&mut client);
    s.journal.take();

    for step in 1..=5 {
        client.set_gamma(control, &table(40_000 - step));
        let set = MonotonicClock.now();
        while s.blue() != Some(40_000 - step) {
            assert!(since(set) < MAX_WAIT, "ramp {step} never shows");
            if !s.flip_pending() {
                client
                    .attach_shm(toplevel, ShmContents::Zero)
                    .expect("a buffer commit");
            }
            s.iterate(Some(&mut client));
        }
    }

    let entries = s.journal.take();
    let count = |e: &TtyEntry| entries.iter().filter(|entry| *entry == e).count();
    assert_eq!(count(&FLIPPED), 5, "{entries:?}");
    assert!(
        count(&TtyEntry::Queue { modeset: false }) >= 5,
        "{entries:?}"
    );
    s.settle(&mut client);
    s.end();
}

/// Decision 5: a client's buffer scanned out stays on its plane, held, under a new ramp, and
/// the client's next one is scanned out as well.
#[test]
fn a_ramp_leaves_a_scanned_out_buffer_on_its_plane() {
    let _slot = GpuSlot::acquire();
    let (mut s, mut client, control) = warmed();
    s.chain().set_planes(FakePlanes {
        primary: true,
        overlays: 0,
        cursor: false,
    });
    let (toplevel, _) = s.map_fullscreen_dmabuf(&mut client);
    s.until(&mut client, "the window's buffer is scanned out", |s, _| {
        !s.chain().on_screen_scanned_out().is_empty()
    });
    s.settle(&mut client);
    s.journal.take();

    s.set_and_show(&mut client, control, 30_000, dp2::CRTC);
    s.settle(&mut client);

    assert_eq!(s.journal.take(), [FLIPPED]);
    assert!(!s.chain().on_screen_scanned_out().is_empty());
    assert!(
        matches!(s.holds()[..], [HoldState::OnScreen(_)]),
        "{:?}",
        s.holds()
    );
    let next = s.fullscreen_dmabuf(&mut client);
    let queued = s.queued();
    client
        .attach_buffer(toplevel, next)
        .expect("a buffer commit");
    s.until(&mut client, "the next buffer is shown", |s, _| {
        s.queued() > queued && !s.flip_pending()
    });
    assert!(!s.chain().on_screen_scanned_out().is_empty());
    s.settle(&mut client);
    s.end();
}

/// Decision 6: the output shows PQ without the ramp, which its client is not told; the ramp
/// set last, meanwhile, comes with the commit that switches back to SDR.
#[test]
fn hdr_holds_the_ramp_back_and_sdr_brings_the_last_one() {
    let _slot = GpuSlot::acquire();
    let (mut s, mut client, control) = warmed();

    s.show_in_color(&mut client, hdr());
    assert_eq!(s.blue(), None, "PQ goes out as it was encoded");
    client.set_gamma(control, &table(20_000));
    s.run_along(&mut client, Duration::from_millis(150));
    assert_eq!(s.blue(), None);
    assert_eq!(client.gamma_events(control), [SIZE], "it is not failed");

    s.show_in_color(&mut client, DesiredColor::Sdr);

    assert_eq!(s.blue(), Some(20_000));
    assert_eq!(s.ramps(), [], "never in a commit of its own");
    s.end();
}

/// Decision 7: kokeWM leaves its VT with the identity on the CRTC, as another master would
/// find it, touches nothing while it is away, and comes back with the ramp set last.
#[test]
fn a_vt_switch_takes_the_ramp_off_and_the_return_brings_it_back() {
    let _slot = GpuSlot::acquire();
    let (mut s, mut client, control) = warmed();

    s.app.switch_vt(3).expect("the seat switches");
    assert_eq!(s.blue(), None);
    s.run_along(&mut client, Duration::from_millis(100));
    assert_eq!(s.blue(), None, "it stays off until the pause");
    assert_eq!(s.journal.take(), [WITHDRAWN, TtyEntry::SwitchVt(3)]);
    s.pause();
    client.set_gamma(control, &table(20_000));
    s.run_along(&mut client, Duration::from_millis(100));
    s.resume_until_flipped(&mut client);

    assert_eq!(s.blue(), Some(20_000));
    assert_eq!(s.ramps(), [], "the activation's color write brought it");
    let kms = s.app.kms.color_kms();
    assert!(kms.borrow().calls_while_paused().is_empty());
    assert_eq!(client.gamma_events(control), [SIZE]);
    s.settle(&mut client);
    s.end();
}

/// Decision 7: a switch that fails, and one that never paused the session (it went to the
/// VT kokeWM is on), give the ramp back.
#[test]
fn a_vt_switch_that_does_not_happen_gives_the_ramp_back() {
    let _slot = GpuSlot::acquire();
    let (mut s, mut client, control) = warmed();
    s.app.vt.fail_next_switches(1);

    assert!(s.app.switch_vt(4).is_err());
    assert_eq!(s.blue(), None);
    s.until(&mut client, "the ramp is back at once", |s, _| {
        s.blue() == Some(40_000)
    });

    let left = MonotonicClock.now();
    s.app.switch_vt(1).expect("the seat is asked");
    s.until(&mut client, "the ramp is back before long", |s, _| {
        s.blue() == Some(40_000)
    });
    assert!(since(left) >= Duration::from_secs(1));
    assert_eq!(client.gamma_events(control), [SIZE]);
    s.settle(&mut client);
    s.end();
}

/// Decision 7: a blocking commit would wait for a flip that never completes (the GPU hangs),
/// and the VT switch, the way out, with it: the ramp stays there.
#[test]
fn a_vt_switch_does_not_wait_for_a_stuck_flip() {
    let _slot = GpuSlot::acquire();
    let (mut s, mut client, control) = warmed();
    s.auto_flip = false;
    s.set_and_show(&mut client, control, 30_000, dp2::CRTC);
    assert!(s.flip_pending());
    s.run_along(&mut client, Duration::from_millis(250));
    s.journal.take();

    s.app.switch_vt(3).expect("the seat switches");

    assert_eq!(s.journal.take(), [TtyEntry::SwitchVt(3)]);
    assert_eq!(s.blue(), Some(30_000));
    s.auto_flip = true;
    s.settle(&mut client);
    s.end();
}

/// Decision 8: a CRTC that is off keeps the ramp, takes a new one at once without an event,
/// and lights with it.
#[test]
fn a_head_that_is_off_takes_the_ramp_and_lights_with_it() {
    let _slot = GpuSlot::acquire();
    let (mut s, mut client, control) = warmed();
    s.app.set_power(DP2, Power::Off).expect("powered off");
    assert_eq!(s.blue(), Some(40_000));
    s.journal.take();

    s.set_and_show(&mut client, control, 20_000, dp2::CRTC);
    s.run_along(&mut client, Duration::from_millis(100));
    assert_eq!(s.journal.take(), [written(RampCommit::AtOnce)]);
    assert!(!s.flip_pending(), "no event comes of it");

    let queued = s.queued();
    s.app.set_power(DP2, Power::On).expect("powered on");
    s.until(&mut client, "the head is on", |s, _| {
        s.queued() > queued && !s.flip_pending()
    });
    assert_eq!(s.blue(), Some(20_000));
    s.settle(&mut client);
    assert_eq!(s.ramps(), []);
    s.end();
}

/// Decision 8: a head lights with what its client set last, however short a while before, and
/// with no ramp if its client is gone (Codex G4).
#[test]
fn a_head_lights_with_the_ramp_set_last() {
    let _slot = GpuSlot::acquire();
    for last in [Some(10_000), None] {
        let (mut s, mut client, control) = warmed();
        s.app.set_power(DP2, Power::Off).expect("powered off");
        s.set_and_show(&mut client, control, 20_000, dp2::CRTC);
        s.run_along(&mut client, Duration::from_millis(10));
        match last {
            Some(blue) => client.set_gamma(control, &table(blue)),
            None => client.destroy_gamma_control(control),
        }
        let token = client.sync();
        s.until(&mut client, "the client is heard", |_, c| {
            c.is_synced(token)
        });

        let queued = s.queued();
        s.app.set_power(DP2, Power::On).expect("powered on");
        s.until(&mut client, "the head lights", |s, _| s.queued() > queued);

        assert_eq!(s.blue(), last, "in its first frame");
        s.settle(&mut client);
        assert_eq!(s.blue(), last);
        s.end();
    }
}

/// Decision 8: whatever a suspend left on the CRTC, the wake's color write puts the ramp
/// there again.
#[test]
fn a_wake_puts_the_ramp_back() {
    let _slot = GpuSlot::acquire();
    let (mut s, sleep) = Session::start_sleeping(LIMITS);
    let (mut client, control) = warm(&mut s);
    let kms = s.app.kms.color_kms();
    kms.borrow_mut().set_value(dp2::CRTC, dp2::GAMMA_LUT, 0);
    assert_eq!(s.blue(), None);

    s.sleep_and_wake(&sleep, Some(&mut client));
    s.until(&mut client, "the head is back", |s, _| !s.waking());

    assert_eq!(s.blue(), Some(40_000));
    assert_eq!(client.gamma_events(control), [SIZE]);
    s.settle(&mut client);
    s.end();
}

/// Decision 8: the ramp is KMS's, not the GPU's: a lost device leaves it on the CRTC, and
/// one set while the device is made anew is shown after.
#[test]
fn a_lost_device_leaves_the_ramp_alone() {
    let _slot = GpuSlot::acquire();
    let (mut s, mut client, control) = warmed();
    inject_loss_at_submission(s.app.runtime.renderer_mut().gpu(), 1);
    let now = s.app.runtime.now();
    let h = s.head();
    h.output
        .invalidate_render_state(InvalidateReason::RenderError);
    let decision = h.clock.handle(ClockEvent::Damage, now);
    s.app.apply(DP2, decision);
    s.until(&mut client, "the loss is seen", |s, _| {
        s.app.recovery.blocks_rendering()
    });
    assert_eq!(s.blue(), Some(40_000));

    client.set_gamma(control, &table(20_000));
    s.until(&mut client, "the new ramp shows", |s, _| {
        s.blue() == Some(20_000)
    });

    assert!(!s.app.recovery.blocks_rendering(), "after the rebuild");
    assert_eq!(client.gamma_events(control), [SIZE]);
    s.settle(&mut client);
    s.end();
}

/// Decision 8: an output in another mode is another output. Its control fails, its CRTC
/// holds the identity, and the ramp of the client's next control is shown. The other head
/// keeps its own.
#[test]
fn a_mode_change_ends_the_control_and_the_next_one_shows_its_ramp() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(DESK);
    let mut client = s.connect();
    let [crtc2, crtc4] = [DP2, DP4].map(|head| s.driven()[&head].1);
    let on_dp2 = s.gamma_control(&mut client, "DP-2");
    let on_dp4 = s.gamma_control(&mut client, "DP-4");
    s.set_and_show(&mut client, on_dp2, 40_000, crtc2);
    s.set_and_show(&mut client, on_dp4, 30_000, crtc4);

    let other = HeadWanted::Enabled(HeadSettings {
        mode: Some(HeadMode::Listed(mode(640, 480, 60_000))),
        ..HeadSettings::default()
    });
    let change = s.heads_change(&[(DP4, other)]);
    let outcome = s.app.change_heads(&change);
    assert!(
        matches!(outcome, HeadsChangeOutcome::Applied),
        "{outcome:?}"
    );
    s.until(&mut client, "the control fails", |_, c| {
        c.gamma_events(on_dp4) == [SIZE, GammaEvent::Failed]
    });

    let crtc = s.driven()[&DP4].1;
    assert_eq!([s.blue_on(crtc4), s.blue_on(crtc)], [None, None]);
    assert_eq!(s.blue_on(crtc2), Some(40_000));
    assert_eq!(client.gamma_events(on_dp2), [SIZE]);
    s.learn_of_outputs(&mut client);
    let next = s.gamma_control(&mut client, "DP-4");
    s.set_and_show(&mut client, next, 20_000, crtc);
    s.until_no_flip_pending("the heads are at rest");
    s.end();
}

/// Decision 8: an unplugged head's CRTC, which another head may take, is left without the
/// ramp, and its client is told.
#[test]
fn an_unplugged_head_leaves_no_ramp_behind() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(DESK);
    let mut client = s.connect();
    let crtc = s.driven()[&DP4].1;
    let control = s.gamma_control(&mut client, "DP-4");
    s.set_and_show(&mut client, control, 30_000, crtc);

    s.app.kms.set_connected(DP4.0, false);
    s.udev.connectors_changed();
    s.until(&mut client, "the control fails", |_, c| {
        c.gamma_events(control) == [SIZE, GammaEvent::Failed]
    });

    assert!(!s.driven().contains_key(&DP4));
    assert_eq!(s.blue_on(crtc), None);
    assert_eq!(s.census().count(GAMMA_BLOB), 0);
    s.until_no_flip_pending("the heads are at rest");
    s.end();
}

/// Decision 8: a head that mirrors another shows no output of its own, and so no ramp,
/// neither its former output's nor its source's.
#[test]
fn a_mirror_shows_no_ramp() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(DESK);
    let mut client = s.connect();
    let [crtc2, crtc4] = [DP2, DP4].map(|head| s.driven()[&head].1);
    let on_dp2 = s.gamma_control(&mut client, "DP-2");
    let on_dp4 = s.gamma_control(&mut client, "DP-4");
    s.set_and_show(&mut client, on_dp2, 40_000, crtc2);
    s.set_and_show(&mut client, on_dp4, 30_000, crtc4);

    let answered = answer(
        &mut s.app,
        Request::OutputMirror {
            output: "DP-4".into(),
            source: Some("DP-2".into()),
            save: false,
        },
    );
    assert_eq!(answered, Response::Ok(Value::Null));
    s.until(&mut client, "the control fails", |_, c| {
        c.gamma_events(on_dp4) == [SIZE, GammaEvent::Failed]
    });
    s.set_and_show(&mut client, on_dp2, 20_000, crtc2);
    s.run_along(&mut client, Duration::from_millis(100));

    let crtc = s.driven()[&DP4].1;
    assert_eq!([s.blue_on(crtc4), s.blue_on(crtc)], [None, None]);
    s.until_no_flip_pending("the heads are at rest");
    s.end();
}

/// Decision 1: the ramp goes with its control, and with its client.
#[test]
fn a_client_that_goes_takes_its_ramp_along() {
    let _slot = GpuSlot::acquire();
    let (mut s, mut client, control) = warmed();
    let name = s.head().name.clone();

    client.destroy_gamma_control(control);
    s.until(&mut client, "the ramp goes", |s, _| s.blue().is_none());
    let control = s.gamma_control(&mut client, &name);
    s.set_and_show(&mut client, control, 30_000, dp2::CRTC);
    drop(client);
    s.until_app("the client's ramp goes", |s| s.blue().is_none());

    assert_eq!(s.census().count(SHELL_GAMMA_CONTROLS), 0);
    assert_eq!(s.census().count(GAMMA_BLOB), 0);
    s.until_no_flip_pending("its flip is done");
    s.end();
}

/// Decision 5: a ramp KMS does not take (refused in a test, too) fails its control, and the
/// output goes on without one.
#[test]
fn a_ramp_kms_refuses_fails_the_control() {
    let _slot = GpuSlot::acquire();
    let (mut s, mut client, control) = warmed();
    let kms = s.app.kms.color_kms();
    kms.borrow_mut().refuse_next(CommitMode::Flip, Errno::INVAL);
    kms.borrow_mut()
        .refuse_next(CommitMode::TestRamp, Errno::INVAL);

    client.set_gamma(control, &table(20_000));
    s.until(&mut client, "the control fails", |_, c| {
        c.gamma_events(control) == [SIZE, GammaEvent::Failed]
    });
    s.until(&mut client, "the identity shows", |s, _| s.blue().is_none());

    s.settle(&mut client);
    s.end();
}

/// Decision 5: a ramp that would need a modeset fails its control as well, the first time it is
/// written (Codex G2). The one it was to replace, which cannot be taken off either, is not
/// tried again and again, and still goes before kokeWM gives the VT away (Codex G1).
#[test]
fn a_ramp_that_needs_a_modeset_fails_the_control_and_the_former_one_goes_with_the_vt() {
    let _slot = GpuSlot::acquire();
    let (mut s, mut client, control) = warmed();
    let kms = s.app.kms.color_kms();
    kms.borrow_mut().needs_modeset(dp2::GAMMA_LUT, true);

    client.set_gamma(control, &table(20_000));
    s.until(&mut client, "the control fails", |_, c| {
        c.gamma_events(control) == [SIZE, GammaEvent::Failed]
    });
    s.run_along(&mut client, Duration::from_millis(250));
    assert_eq!(s.ramps(), [FLIPPED, FLIPPED], "the ramp, then the identity");
    s.run_along(&mut client, Duration::from_millis(250));
    assert_eq!(s.ramps().len(), 2, "neither is tried again");
    assert_eq!(s.blue(), Some(40_000), "what the CRTC shows");

    kms.borrow_mut().needs_modeset(dp2::GAMMA_LUT, false);
    s.journal.take();
    s.app.switch_vt(3).expect("the seat switches");
    assert_eq!(s.blue(), None);
    assert_eq!(s.journal.take(), [WITHDRAWN, TtyEntry::SwitchVt(3)]);
    s.settle(&mut client);
    s.end();
}

/// Decision 5: a ramp KMS takes not now (the CRTC is busy) is tried again.
#[test]
fn a_ramp_that_meets_a_busy_crtc_is_tried_again() {
    let _slot = GpuSlot::acquire();
    let (mut s, mut client, control) = warmed();
    s.app
        .kms
        .color_kms()
        .borrow_mut()
        .refuse_next(CommitMode::Flip, Errno::BUSY);

    s.set_and_show(&mut client, control, 20_000, dp2::CRTC);

    assert_eq!(s.ramps(), [FLIPPED, FLIPPED]);
    assert_eq!(client.gamma_events(control), [SIZE]);
    s.settle(&mut client);
    s.end();
}

/// Decision 7: the exit leaves the identity on the CRTC and no blob of the ramp, whether
/// the output shows SDR or HDR, or is off.
#[test]
fn the_exit_leaves_no_ramp_behind() {
    enum Showing {
        Sdr,
        Hdr,
        Nothing,
    }
    let _slot = GpuSlot::acquire();
    for showing in [Showing::Sdr, Showing::Hdr, Showing::Nothing] {
        let mut s = Session::start(&["--census-check"]);
        let (mut client, _) = warm(&mut s);
        match showing {
            Showing::Sdr => {}
            Showing::Hdr => s.show_in_color(&mut client, hdr()),
            Showing::Nothing => s.app.set_power(DP2, Power::Off).expect("powered off"),
        }
        let kms = s.app.kms.color_kms();
        s.app.stop.stop(Stop::Requested);

        let status = s.exit(true, ValidationMode::Fatal);

        assert_eq!(status.expect("a clean exit"), ExitStatus::Success);
        let kms = kms.borrow();
        assert_eq!(kms.value(dp2::CRTC, dp2::GAMMA_LUT), Some(0));
        assert!(kms.owned_blobs().is_empty(), "{:?}", kms.owned_blobs());
    }
}
