// SPDX-License-Identifier: GPL-3.0-or-later
//! M2 O5 in the TTY loop (m2-plan 3.26): a head powered off has its CRTC turned off (after
//! the flip pending then) and shows nothing, while the fallback answers its clients' frame
//! callbacks and fifo barriers; it stays off across a VT round trip, a color is refused
//! while it is off, and powering it on resumes it with a modeset. The DPMS timeout, input
//! and kokectl reach the heads through the state's asks. A hundred cycles leave the census
//! at its baseline (the resume test frame, `testkit::resume_cycles`).
//!
//! wlr-output-power-management's controls (m6-plan 3.24, C-11): a control is told `mode(off)`
//! once the head's CRTC is off (after the flip pending then, not while it turns off), and
//! `mode(on)` again when KMS refuses the off; the head asked off by a client stays off
//! through input, which wakes only what the DPMS timeout put off; nothing is drawn while it
//! is off and one full frame when it comes on; a `set_mode` while the session is paused is
//! carried out as it would be then; kokectl and the client undo each other's off.

use std::time::Duration;

use koke_geom::Point;
use koke_gpu::testing::GpuSlot;
use koke_ipc::{OutputSelector, Request, Response, Value};
use smithay::backend::drm::DrmEventTime;

use super::Session;
use crate::app::clock::MonotonicClock;
use crate::app::control::{BackendControl as _, ControlError};
use crate::app::ipc;
use crate::config;
use crate::input::InputEvent;
use crate::output::configure::{
    ColorOverrides, ConfigureError, DesiredColor, DesiredOutputs, HeadId, Power,
};
use crate::testkit::client::{
    ClientOutputPower, ClientToplevel, OutputPowerEvent, POWER_OFF, POWER_ON, ShmContents,
    TestClient,
};
use crate::testkit::fake_color_kms::dp2;
use crate::testkit::fake_scanout::CommitFailure;
use crate::testkit::resume_cycles::{CYCLES, ResumeCycles};
use crate::testkit::tty_journal::TtyEntry;

/// The one head of the sessions.
const DP2: HeadId = HeadId(dp2::CONNECTOR);

impl Session {
    /// Whether the state shows the one head's output as lit and as powered.
    pub(super) fn lit_and_powered(&mut self) -> (bool, bool) {
        let id = self.head().id;
        let entry = self
            .app
            .runtime
            .state()
            .outputs
            .get(id)
            .expect("the head's output");
        (entry.lit, entry.powered)
    }

    /// The heads go off after a second without input from now on, however long the start took.
    fn times_out_after_a_second(&mut self) {
        let config = config::parse("[power]\ndpms_timeout = 1\n").expect("valid");
        self.app.runtime.state_mut().use_config(config);
    }

    /// Whether the journal since it was last taken has a draw or a commit.
    fn drew(&self) -> bool {
        self.journal
            .entries()
            .iter()
            .any(|e| matches!(e, TtyEntry::Draw { .. } | TtyEntry::Queue { .. }))
    }

    /// Powers every head on or off as `kokectl output * power on|off` does (through what the
    /// app wants of their monitors), and iterates once.
    pub(super) fn power_all(&mut self, on: bool) {
        let response = ipc::answer(
            &mut self.app,
            Request::OutputPower {
                output: OutputSelector::All,
                on,
            },
        );
        assert_eq!(response, Response::Ok(Value::Null));
        self.iterate(None);
    }

    /// The power the app shows and wants of the one head.
    fn shown_and_wanted_power(&self) -> (Option<Power>, Option<Power>) {
        let power = |outputs: &DesiredOutputs| outputs.get(DP2).map(|o| o.power);
        (power(&self.app.shown), power(&self.app.desired))
    }

    /// A power control of the one head's output for `client`, told its first mode.
    fn power_control(&mut self, client: &mut TestClient) -> ClientOutputPower {
        let name = self.head().name.clone();
        let control = client.output_power(&name).expect("a control");
        self.until(client, "the control is told the mode", |_, c| {
            !c.output_power_events(control).is_empty()
        });
        control
    }

    /// Iterates until `control` was told `n` events in all.
    fn until_told(&mut self, client: &mut TestClient, control: ClientOutputPower, n: usize) {
        self.until(client, "the control is told", |_, c| {
            c.output_power_events(control).len() >= n
        });
    }

    /// Queues a frame of `toplevel` and keeps its flip pending (`auto_flip` off).
    fn queue_and_hold(&mut self, client: &mut TestClient, toplevel: ClientToplevel) {
        self.auto_flip = false;
        let queued = self.queued();
        client
            .attach_shm(toplevel, ShmContents::Zero)
            .expect("a buffer commit");
        self.until(client, "a frame is queued", |s, _| s.queued() > queued);
    }

    /// Powers the one head on and waits until the frame that turns it on is flipped (with
    /// `auto_flip`).
    fn power_on(&mut self, client: Option<&mut TestClient>) {
        let queued = self.queued();
        self.app.set_power(DP2, Power::On).expect("powered on");
        match client {
            Some(client) => {
                self.until(client, "the head is on", |s, _| {
                    s.queued() > queued && !s.flip_pending()
                });
            }
            None => self.until_app("the head is on", |s| {
                s.queued() > queued && !s.flip_pending()
            }),
        }
    }
}

/// A head powered off has its CRTC turned off at once (no flip pending) and draws nothing,
/// also with damage; powered on, it is resumed and drawn in full in a modeset.
#[test]
fn a_head_powered_off_shows_nothing_until_it_is_powered_on() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    s.journal.take();

    s.app.set_power(DP2, Power::Off).expect("powered off");
    s.app
        .set_power(DP2, Power::Off)
        .expect("off again is nothing");

    assert_eq!(s.journal.take(), [TtyEntry::TurnOff]);
    assert_eq!(s.lit_and_powered(), (false, false));
    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a buffer commit");
    for _ in 0..20 {
        s.iterate(Some(&mut client));
    }
    assert!(!s.drew(), "{:?}", s.journal.entries());

    s.power_on(Some(&mut client));

    let journal = s.journal.take();
    assert_eq!(
        journal[..3],
        [
            TtyEntry::ChainResume,
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: true }
        ],
        "{journal:?}"
    );
    assert_eq!(s.lit_and_powered(), (true, true));
    s.end();
}

/// The AMD machine (judgment-log 143.5): the power off left the head's planes without a
/// framebuffer, so the modeset that powers it on sends its event at once without a time:
/// that event flips the frame that turns the head on (each DPMS timeout would otherwise end
/// the session there 12 s later).
#[test]
fn a_head_powered_on_is_flipped_by_an_event_without_a_time() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame_alone();
    s.app.set_power(DP2, Power::Off).expect("powered off");
    assert!(s.journal.take().contains(&TtyEntry::TurnOff));
    s.auto_flip = false;

    let queued = s.queued();
    s.app.set_power(DP2, Power::On).expect("powered on");
    s.until_app("the frame that turns the head on is queued", |s| {
        s.queued() > queued
    });
    assert!(
        s.journal
            .take()
            .contains(&TtyEntry::Queue { modeset: true }),
        "a modeset"
    );
    s.wait_for_the_gpu();
    s.deliver_vblank(DrmEventTime::Monotonic(Duration::ZERO));

    assert!(!s.flip_pending(), "the head is on");
    assert_eq!(s.lit_and_powered(), (true, true));
    s.auto_flip = true;
    s.end();
}

/// A head powered off while a flip is pending stops drawing at once, and its CRTC is turned
/// off at that flip's vblank (the blocking modeset never races a flip).
#[test]
fn a_head_powered_off_while_a_flip_is_pending_is_turned_off_at_its_flip() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    s.auto_flip = false;
    let queued = s.queued();
    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a buffer commit");
    s.until(&mut client, "a frame is queued", |s, _| s.queued() > queued);
    s.journal.take();

    s.app.set_power(DP2, Power::Off).expect("powered off");

    assert!(s.journal.take().is_empty(), "the flip is pending");
    assert_eq!(
        s.lit_and_powered(),
        (false, true),
        "dark, and powered off once its CRTC is off"
    );
    s.flip();
    assert_eq!(s.journal.take(), [TtyEntry::Flip, TtyEntry::TurnOff]);
    assert_eq!(s.lit_and_powered(), (false, false));
    s.auto_flip = true;
    s.power_on(Some(&mut client));
    s.end();
}

/// m2-plan O5 (L2): while the head is off, the fallback answers its clients' frame callbacks
/// and lets their fifo barriers go; nothing is drawn.
#[test]
fn frame_callbacks_and_fifo_go_on_while_the_head_is_off() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    client.create_fifo(toplevel).expect("a fifo");
    s.app.set_power(DP2, Power::Off).expect("powered off");
    s.journal.take();

    let done = client.frames_done(toplevel);
    client.request_frame(toplevel).expect("a frame request");
    s.until(&mut client, "the callback is answered", |_, c| {
        c.frames_done(toplevel) > done
    });

    client.fifo(toplevel, true, false).expect("set a barrier");
    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a buffer commit");
    client.fifo(toplevel, true, true).expect("wait for it");
    let done = client.frames_done(toplevel);
    client.request_frame(toplevel).expect("a frame request");
    s.until(&mut client, "the waiting commit applies", |_, c| {
        c.frames_done(toplevel) > done
    });

    assert!(!s.drew(), "{:?}", s.journal.entries());
    s.end();
}

/// m2-plan O5 (L2): a head powered off stays off across a VT round trip: the activation
/// does not resume it; powered on while paused, it is resumed by the activation.
#[test]
fn a_head_powered_off_stays_off_after_a_vt_round_trip() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame_alone();
    s.app.set_power(DP2, Power::Off).expect("powered off");
    s.journal.take();

    s.pause();
    s.iterate(None);
    s.activate();
    s.run_for(Duration::from_millis(100));

    assert_eq!(
        s.journal.take(),
        [TtyEntry::KmsPause, TtyEntry::KmsActivate],
        "the head is not resumed"
    );
    assert_eq!(s.lit_and_powered(), (false, false));
    s.power_on(None);
    assert_eq!(s.lit_and_powered(), (true, true));

    s.app.set_power(DP2, Power::Off).expect("powered off");
    s.pause();
    s.app
        .set_power(DP2, Power::On)
        .expect("powered on while paused");
    assert_eq!(
        s.lit_and_powered(),
        (false, true),
        "dark until the activation"
    );
    let queued = s.queued();
    s.activate();
    s.until_app("the resume's frame is flipped", |s| {
        s.queued() > queued && !s.flip_pending()
    });
    assert_eq!(s.lit_and_powered(), (true, true));
    s.end();
}

/// A head that is not driven cannot be powered; a color is refused while the head is off.
#[test]
fn an_unknown_head_and_a_color_while_off_are_refused() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();

    let unknown = s.app.set_power(HeadId(7), Power::Off);
    s.app.set_power(DP2, Power::Off).expect("powered off");
    let color = s
        .app
        .set_color(DP2, DesiredColor::Hdr(ColorOverrides::default()));

    assert!(
        matches!(
            unknown,
            Err(ControlError::Configure(ConfigureError::UnknownHead(
                HeadId(7)
            )))
        ),
        "{unknown:?}"
    );
    assert!(matches!(color, Err(ControlError::Refused(_))), "{color:?}");
    assert!(!s.head().hdr.held(), "no switch");
    s.end();
}

/// A color switch holds the head: it is not powered off until the switch ends.
#[test]
fn a_head_is_not_powered_off_while_a_color_switch_holds_it() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    s.app
        .set_color(DP2, DesiredColor::Hdr(ColorOverrides::default()))
        .expect("DP-2 takes PQ");
    assert!(s.head().hdr.held());

    let refused = s.app.set_power(DP2, Power::Off);

    assert!(
        matches!(refused, Err(ControlError::Refused(_))),
        "{refused:?}"
    );
    assert_eq!(s.lit_and_powered(), (true, true));
    s.until_app("the switch ends", |s| !s.head().hdr.held());
    s.app.set_power(DP2, Power::Off).expect("powered off");
    s.end();
}

/// m2-plan 3.26: the DPMS timeout powers the head off; input powers it on again.
#[test]
fn the_dpms_timeout_powers_the_head_off_and_input_powers_it_on() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    s.times_out_after_a_second();

    s.until_app("the timeout turns the head off", |s| {
        s.journal.entries().contains(&TtyEntry::TurnOff)
    });
    assert_eq!(s.lit_and_powered(), (false, false));
    let queued = s.queued();
    s.app.on_input(InputEvent::PointerMotion {
        delta: Point::new(1.0, 0.0),
        unaccel: Point::new(1.0, 0.0),
        time_us: 1_000,
    });
    s.until_app("input turns it on", |s| {
        s.queued() > queued && !s.flip_pending()
    });

    assert_eq!(s.lit_and_powered(), (true, true));
    s.end();
}

/// J-4017 (a), CP-M6-3 G1-1: KMS refusing the power on of the input's wake leaves the head
/// the input's to wake (held off for the idleness, not as if from outside): it is asked again a
/// second later (ADR-049 decision 10), and the next input's then. So is one whose explicit on KMS
/// refused, as no other head shows the desktop. A head asked off from outside stays off through
/// input.
#[test]
fn a_wake_kms_refused_is_asked_again_by_the_next_input() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    s.times_out_after_a_second();
    let motion = |s: &mut Session| {
        s.app.on_input(InputEvent::PointerMotion {
            delta: Point::new(1.0, 0.0),
            unaccel: Point::new(1.0, 0.0),
            time_us: 1_000,
        });
    };
    s.until_app("the timeout turns the head off", |s| {
        s.journal.entries().contains(&TtyEntry::TurnOff)
    });
    let tries = |s: &Session| {
        let entries = s.journal.entries();
        let resumes = entries.iter().filter(|e| **e == TtyEntry::ChainResume);
        resumes.count()
    };
    s.chain().fail_next_resumes(1);
    s.journal.take();

    motion(&mut s);
    s.until_app("the wake is tried", |s| tries(s) > 0);
    for _ in 0..5 {
        s.iterate(None);
    }
    assert!(!s.app.head_on(DP2), "KMS refused the power on");
    assert_eq!(tries(&s), 1, "it is left alone for a second");
    assert_eq!(s.lit_and_powered(), (false, false));
    let queued = s.queued();
    motion(&mut s);
    s.until_app("the next input turns it on", |s| {
        s.app.head_on(DP2) && s.queued() > queued && !s.flip_pending()
    });
    assert_eq!(s.lit_and_powered(), (true, true));

    s.power_all(false);
    s.until_app("kokectl turns the head off", |s| {
        s.lit_and_powered() == (false, false)
    });
    motion(&mut s);
    for _ in 0..20 {
        s.iterate(None);
    }
    assert!(!s.app.head_on(DP2), "input leaves the outside's off");
    s.chain().fail_next_resumes(1);
    s.journal.take();
    let refused = ipc::answer(
        &mut s.app,
        Request::OutputPower {
            output: OutputSelector::All,
            on: true,
        },
    );
    assert!(matches!(refused, Response::Error { .. }), "{refused:?}");
    for _ in 0..20 {
        s.iterate(None);
    }
    assert!(!s.app.head_on(DP2), "KMS refused the explicit on");
    assert_eq!(tries(&s), 1, "it is not asked time and again");
    s.until_app("it is on a second later", |s| s.app.head_on(DP2));
    assert_eq!(
        s.shown_and_wanted_power(),
        (Some(Power::On), Some(Power::On))
    );
    s.end();
}

/// KMS refuses the explicit on, and more after it. A mouse that moves on has the head on, though it
/// moves again before a second passed.
#[test]
fn a_mouse_that_moves_on_wakes_a_head_kms_refused() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    s.power_all(false);
    s.until_app("kokectl turns the head off", |s| {
        s.lit_and_powered() == (false, false)
    });
    s.chain().fail_next_resumes(3);
    let on = Request::OutputPower {
        output: OutputSelector::All,
        on: true,
    };
    let refused = ipc::answer(&mut s.app, on);
    assert!(matches!(refused, Response::Error { .. }), "{refused:?}");
    s.iterate(None);
    s.until_app("the head is on", |s| {
        s.app.runtime.state_mut().user_activity();
        s.app.head_on(DP2)
    });
    s.end();
}

/// One movement of the mouse just after KMS refused the wake is enough: nobody has to move it again
/// once KMS may be asked. It is asked once then.
#[test]
fn an_input_just_after_a_refusal_counts_a_second_later() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    s.app.runtime.state_mut().dpms_idle();
    s.until_app("the head is off", |s| s.lit_and_powered() == (false, false));
    s.chain().fail_next_resumes(2);
    s.journal.take();
    s.app.runtime.state_mut().user_activity();
    s.run_for(Duration::from_millis(100));
    s.app.runtime.state_mut().user_activity();
    s.run_for(Duration::from_millis(100));
    assert!(!s.app.head_on(DP2));
    s.until_app("the head is on", |s| s.app.head_on(DP2));
    let entries = s.journal.take();
    let resumes = entries.iter().filter(|e| **e == TtyEntry::ChainResume);
    assert_eq!(resumes.count(), 2, "{entries:?}");
    s.end();
}

/// The DPMS timeout counts only while kokeWM shows something (CP-M2-5): a session paused for
/// longer than the timeout (the user on another VT) comes back to a lit head, and the
/// timeout counts again from the activation.
#[test]
fn the_dpms_timeout_does_not_count_while_the_session_is_paused() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    s.times_out_after_a_second();

    s.pause();
    s.run_for(Duration::from_millis(1500));
    s.activate();
    s.run_for(Duration::from_millis(100));

    assert_eq!(
        s.lit_and_powered(),
        (true, true),
        "lit after the activation"
    );
    s.until_app("the timeout turns the head off", |s| {
        s.journal.entries().contains(&TtyEntry::TurnOff)
    });
    assert_eq!(s.lit_and_powered(), (false, false));
    s.end();
}

/// ADR-019 decision 2 (a power the backend refuses leaves the head as it was): KMS refusing
/// to turn the CRTC off at the flip pending when the head was powered off leaves the head
/// on, as a refusal at once does. It is lit and powered, and drawn again in a page flip (its
/// CRTC still shows its frame); its power off is no longer wanted, so that asking for it
/// again tries it again.
#[test]
fn a_head_whose_crtc_kms_refuses_to_turn_off_at_its_flip_stays_on() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    s.queue_and_hold(&mut client, toplevel);
    s.chain().fail_next_turn_off(CommitFailure::Kms);
    s.journal.take();

    s.power_all(false);
    assert!(s.journal.take().is_empty(), "the flip is pending");
    assert_eq!(s.lit_and_powered(), (false, true));
    s.flip();

    assert_eq!(s.journal.take(), [TtyEntry::Flip, TtyEntry::TurnOff]);
    assert!(s.app.head_on(DP2), "the head stays on");
    assert_eq!(s.lit_and_powered(), (true, true));
    assert_eq!(
        s.shown_and_wanted_power(),
        (Some(Power::On), Some(Power::On)),
        "shown on, and no longer wanted off"
    );
    s.auto_flip = true;
    let queued = s.queued();
    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a buffer commit");
    s.until(&mut client, "a frame is flipped", |s, _| {
        s.queued() > queued && !s.flip_pending()
    });
    let journal = s.journal.take();
    assert!(
        journal.contains(&TtyEntry::Queue { modeset: false }),
        "{journal:?}"
    );
    assert!(
        !journal
            .iter()
            .any(|e| matches!(e, TtyEntry::ChainResume | TtyEntry::Queue { modeset: true })),
        "the CRTC was not turned off: {journal:?}"
    );

    s.power_all(false);

    assert_eq!(s.journal.take(), [TtyEntry::TurnOff], "asked again");
    assert_eq!(s.lit_and_powered(), (false, false));
    s.end();
}

/// A head that loses the DRM master as its CRTC is turned off at its flip (the seat took
/// the master before the pause came) stays off: the activation turns every CRTC off, and
/// leaves a head that is off as it is.
#[test]
fn a_head_that_loses_master_while_turning_off_stays_off() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    s.queue_and_hold(&mut client, toplevel);
    s.chain().fail_next_turn_off(CommitFailure::NotMaster);
    s.power_all(false);
    s.journal.take();

    s.flip();

    assert_eq!(s.journal.take(), [TtyEntry::Flip, TtyEntry::TurnOff]);
    assert!(!s.app.head_on(DP2));
    assert_eq!(s.lit_and_powered(), (false, false));
    assert_eq!(
        s.shown_and_wanted_power(),
        (Some(Power::Off), Some(Power::Off))
    );
    s.auto_flip = true;
    s.pause();
    s.iterate(Some(&mut client));
    s.activate();
    s.run_for(Duration::from_millis(100));
    assert_eq!(
        s.journal.take(),
        [TtyEntry::KmsPause, TtyEntry::KmsActivate],
        "the head is not resumed"
    );
    assert_eq!(s.lit_and_powered(), (false, false));
    s.end();
}

/// `kokectl output * power off|on` reaches the head through what the app wants of its
/// monitor (O3's path, `IpcTarget::power_outputs`), and that keeps it off across a VT round
/// trip.
#[test]
fn kokectl_powers_the_heads_off_and_on() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame_alone();
    s.power_all(false);
    assert!(s.journal.take().contains(&TtyEntry::TurnOff));
    assert_eq!(s.lit_and_powered(), (false, false));
    s.pause();
    s.activate();
    s.run_for(Duration::from_millis(100));
    assert!(
        !s.drew(),
        "what the app wants stays off across a VT round trip"
    );
    assert_eq!(s.lit_and_powered(), (false, false));
    let queued = s.queued();
    s.power_all(true);
    s.until_app("the head is on", |s| {
        s.queued() > queued && !s.flip_pending()
    });
    assert_eq!(s.lit_and_powered(), (true, true));
    s.end();
}

/// m2-plan O5 (L3), O7: a hundred power cycles with a client's window shown leave the census
/// at its baseline (compared as after a VT round trip); each power on is timed until the
/// frame that turns the head on is flipped.
#[test]
fn a_hundred_power_cycles_leave_the_census_at_its_baseline() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    s.map_window(&mut client);
    s.app.set_power(DP2, Power::Off).expect("powered off");
    s.power_on(Some(&mut client));
    s.settle(&mut client);
    let mut cycles = ResumeCycles::new("power cycles", MonotonicClock, s.app.settled_census());

    for _ in 0..CYCLES {
        s.app.set_power(DP2, Power::Off).expect("powered off");
        s.iterate(Some(&mut client));
        cycles.resume(|| s.power_on(Some(&mut client)));
    }
    s.settle(&mut client);

    cycles.finish(&s.app.settled_census());
    s.journal.take();
    s.end();
}

const ON: OutputPowerEvent = OutputPowerEvent::Mode(POWER_ON);
const OFF: OutputPowerEvent = OutputPowerEvent::Mode(POWER_OFF);

/// m6-plan 3.24: a client's off reaches the head while a flip is pending; its controls are
/// told `mode(off)` only once the CRTC is off at that flip. Nothing is drawn while it is off,
/// also with a commit of the window; the client's on draws one full frame in a modeset.
#[test]
fn output_power_off_is_told_after_the_flip_and_asks_no_frame() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    let control = s.power_control(&mut client);
    let watching = s.power_control(&mut client);
    s.queue_and_hold(&mut client, toplevel);
    s.journal.take();

    client.set_output_power_mode(control, POWER_OFF);
    for _ in 0..5 {
        s.iterate(Some(&mut client));
    }
    assert!(s.journal.take().is_empty(), "the flip is pending");
    assert_eq!(s.lit_and_powered(), (false, true));
    assert_eq!(client.output_power_events(control), [ON], "turning off");

    s.flip();
    assert_eq!(s.journal.take(), [TtyEntry::Flip, TtyEntry::TurnOff]);
    s.until_told(&mut client, control, 2);
    s.until_told(&mut client, watching, 2);
    assert_eq!(client.output_power_events(control), [ON, OFF]);
    assert_eq!(client.output_power_events(watching), [ON, OFF]);
    assert_eq!(s.lit_and_powered(), (false, false));

    s.auto_flip = true;
    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a buffer commit");
    for _ in 0..20 {
        s.iterate(Some(&mut client));
    }
    assert!(!s.drew(), "no frame while off: {:?}", s.journal.entries());

    let queued = s.queued();
    client.set_output_power_mode(control, POWER_ON);
    s.until(&mut client, "the head is on", |s, c| {
        s.queued() > queued && !s.flip_pending() && c.output_power_events(control).len() == 3
    });
    let journal = s.journal.take();
    assert_eq!(
        journal[..3],
        [
            TtyEntry::ChainResume,
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: true }
        ],
        "{journal:?}"
    );
    assert_eq!(client.output_power_events(control), [ON, OFF, ON]);
    s.end();
}

/// ADR-030 decision 24: KMS refusing the client's off, at the flip or at once (a color
/// switch holds the head), leaves the head on, and the controls are told `mode(on)` again
/// (not `failed`).
#[test]
fn output_power_kms_refusing_the_off_tells_on() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    let control = s.power_control(&mut client);
    s.queue_and_hold(&mut client, toplevel);
    s.chain().fail_next_turn_off(CommitFailure::Kms);

    client.set_output_power_mode(control, POWER_OFF);
    for _ in 0..3 {
        s.iterate(Some(&mut client));
    }
    s.flip();
    s.until_told(&mut client, control, 2);

    assert_eq!(client.output_power_events(control), [ON, ON]);
    assert!(s.app.head_on(DP2), "the head stays on");
    s.auto_flip = true;
    s.settle(&mut client);

    s.app
        .set_color(DP2, DesiredColor::Hdr(ColorOverrides::default()))
        .expect("DP-2 takes PQ");
    client.set_output_power_mode(control, POWER_OFF);
    s.until_told(&mut client, control, 3);
    assert_eq!(client.output_power_events(control), [ON, ON, ON]);
    assert!(s.app.head_on(DP2), "refused at once: the switch holds it");
    s.end();
}

/// m6-plan 12.10 (a): an output a client asked off stays off through input; once the
/// client asks it on, the DPMS timeout's off is undone by input again. The controls follow.
#[test]
fn output_power_external_off_is_not_woken_by_input_but_the_idle_off_is() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let control = s.power_control(&mut client);
    let motion = |s: &mut Session| {
        s.app.on_input(InputEvent::PointerMotion {
            delta: Point::new(1.0, 0.0),
            unaccel: Point::new(1.0, 0.0),
            time_us: 1_000,
        });
    };

    client.set_output_power_mode(control, POWER_OFF);
    s.until_told(&mut client, control, 2);
    assert_eq!(client.output_power_events(control), [ON, OFF]);
    motion(&mut s);
    for _ in 0..20 {
        s.iterate(Some(&mut client));
    }
    assert!(!s.app.head_on(DP2), "input leaves the client's off");
    assert_eq!(client.output_power_events(control), [ON, OFF]);

    client.set_output_power_mode(control, POWER_ON);
    s.until(&mut client, "the client's on", |s, c| {
        s.app.head_on(DP2) && c.output_power_events(control).len() == 3
    });
    s.times_out_after_a_second();
    s.until(&mut client, "the timeout turns the head off", |_, c| {
        c.output_power_events(control).len() == 4
    });
    assert_eq!(client.output_power_events(control), [ON, OFF, ON, OFF]);
    motion(&mut s);
    s.until(&mut client, "input turns it on", |s, c| {
        s.app.head_on(DP2) && c.output_power_events(control).len() == 5
    });
    assert_eq!(client.output_power_events(control), [ON, OFF, ON, OFF, ON]);
    s.end();
}

/// 4.4a (A3): a `set_mode` while the session is paused keeps its reason and is carried out
/// as it would be then (the head is marked off, and told so); the activation leaves the
/// head off, and the client's on resumes it.
#[test]
fn output_power_set_while_the_session_is_paused() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let control = s.power_control(&mut client);
    s.pause();
    s.iterate(Some(&mut client));
    s.journal.take();

    client.set_output_power_mode(control, POWER_OFF);
    s.until_told(&mut client, control, 2);
    assert_eq!(client.output_power_events(control), [ON, OFF]);
    assert_eq!(s.lit_and_powered(), (false, false));

    s.activate();
    s.run_for(Duration::from_millis(100));
    assert_eq!(
        s.journal.take(),
        [TtyEntry::KmsActivate],
        "the head is not resumed"
    );
    let queued = s.queued();
    client.set_output_power_mode(control, POWER_ON);
    s.until(&mut client, "the head is on", |s, c| {
        s.queued() > queued && !s.flip_pending() && c.output_power_events(control).len() == 3
    });
    assert_eq!(s.lit_and_powered(), (true, true));
    s.end();
}

/// kokectl's `output … power` and a client's `set_mode` are both asks in so many words: each
/// undoes the other's off, and the controls are told every change.
#[test]
fn output_power_and_kokectl_undo_each_others_off() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let control = s.power_control(&mut client);

    s.power_all(false);
    s.until_told(&mut client, control, 2);
    client.set_output_power_mode(control, POWER_ON);
    s.until(&mut client, "the client's on", |s, c| {
        s.app.head_on(DP2) && c.output_power_events(control).len() == 3
    });
    client.set_output_power_mode(control, POWER_OFF);
    s.until_told(&mut client, control, 4);
    s.power_all(true);
    s.until(&mut client, "kokectl's on", |s, c| {
        s.app.head_on(DP2) && c.output_power_events(control).len() == 5
    });

    assert_eq!(client.output_power_events(control), [ON, OFF, ON, OFF, ON]);
    s.end();
}
