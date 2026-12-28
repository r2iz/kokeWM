// SPDX-License-Identifier: GPL-3.0-or-later
//! Nothing is lit, though nobody asked for that: KMS refuses what is to be, and other ways to light
//! a head are tried until one does (ADR-049 decision 10).

use std::cell::RefCell;

use koke_time::{Clock as _, MonoTime};

use super::*;
use crate::app::clock::MonotonicClock;
use crate::output::configure::Power;
use crate::output::drm::ScanoutError;
use crate::testkit::tty_journal::TtyEntry;

/// KMS took the panel in no mode as the monitor went, so no head has an output an input could wake.
#[test]
fn an_input_drives_a_head_though_none_has_an_output() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start_laptop(&dir, "");
    s.replug(PANEL, |s| s.refuse_all_of(PANEL));
    s.unplug(MONITOR);
    s.until_app("nothing is lit", |s| s.heads_on().is_empty());
    s.run_for(Duration::from_millis(2_500));
    assert_eq!(s.heads_on(), []);

    s.app.kms.accept_chains(PANEL.0);
    s.app.runtime.state_mut().user_activity();
    s.until_app("the panel is lit", |s| s.heads_on() == [PANEL]);
    assert_eq!(s.panel_refresh(), Some(60_000));
}

/// Neither what is wanted of the panel nor its preferred mode works any more, and another one does.
/// It is lit so until something changes, and what is wanted of it stays as it was.
#[test]
fn the_last_head_is_lit_in_whatever_mode_it_takes() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start_laptop(&dir, "panel_off_when_lid_closed = true");
    s.turn_lid(true);
    s.refuse_fast(false);
    let preferred = mode_facts(320, 240, 60_000, true);
    s.app.kms.refuse_chains_in(PANEL.0, preferred);
    s.unplug(MONITOR);
    s.until_app("the panel is lit", |s| s.heads_on() == [PANEL]);
    assert_eq!(s.panel_refresh(), Some(50_000));

    s.app.kms.accept_chains(PANEL.0);
    s.run_for(Duration::from_millis(1_500));
    assert_eq!(s.panel_refresh(), Some(50_000), "it does not flicker");
    s.pause();
    s.iterate(None);
    s.activate();
    s.until_app("it is lit as wanted", |s| s.panel_refresh() == Some(60_000));
    assert_eq!(s.heads_on(), [PANEL]);
}

/// The panel mirrors the monitor, which stays off after the idleness. KMS refuses at first to have
/// the panel show the desktop instead, or does so as long as the monitor is driven beside it.
#[test]
fn a_mirror_shows_the_desktop_as_its_source_stays_off() {
    let _slot = GpuSlot::acquire();
    for passes in [true, false] {
        let dir = tempfile::tempdir().expect("a directory");
        let mirror = "[[output]]\nmatch = { connector = \"eDP-1\" }\nmirror = \"DP-2\"\n";
        std::fs::write(dir.path().join("outputs.toml"), mirror).expect("written");
        let mut s = Session::start_laptop(&dir, "");
        let shows_the_desktop = |s: &Session| {
            let panel = s.app.shown.enabled(PANEL);
            s.heads_on().contains(&PANEL) && panel.is_some_and(|output| output.is_laid_out())
        };
        assert_eq!(s.heads_on(), [MONITOR, PANEL]);
        s.app.runtime.state_mut().dpms_idle();
        s.until_app("the heads are off", |s| s.heads_on().is_empty());
        s.stays_off(MONITOR);
        let modes = s.app.kms.connector(PANEL.0).expect("a connector").modes;
        let connector = PANEL.0;
        let refusals = modes
            .into_iter()
            .map(|mode| ConfigRefusal::Mode { connector, mode });
        for refusal in refusals.filter(|_| passes) {
            s.app.kms.refuse_configurations(refusal);
        }
        if !passes {
            let both = ConfigRefusal::DrivenCrtcs { max: 1 };
            s.app.kms.refuse_configurations(both);
        }

        s.app.runtime.state_mut().user_activity();
        s.run_for(Duration::from_millis(300));
        if passes {
            assert!(!shows_the_desktop(&s), "refused at first");
            s.app.kms.accept_configurations();
        }
        s.until_app("the panel shows the desktop", |s| shows_the_desktop(s));
        s.end();
    }
}

/// The input's wake, and each try after it, is refused. A mouse that moves all the time has KMS
/// asked no more than once a second.
#[test]
fn a_monitor_that_stays_off_is_not_asked_by_each_input() {
    let _slot = GpuSlot::acquire();
    for sleeps in [false, true] {
        let dir = tempfile::tempdir().expect("a directory");
        let mut s = Session::start_laptop(&dir, "");
        if sleeps {
            s.every_head_to_sleep();
        } else {
            s.app.runtime.state_mut().dpms_idle();
            s.until_app("the heads are off", |s| s.heads_on().is_empty());
        }
        s.stays_off(MONITOR);
        s.journal.take();
        if sleeps {
            s.app.runtime.state_mut().resumed_from_sleep();
        } else {
            s.app.runtime.state_mut().user_activity();
        }
        s.until_app("the panel is on", |s| s.heads_on() == [PANEL]);
        let start = s.app.runtime.now();
        let mut inputs = 0;
        while s.app.runtime.now().saturating_duration_since(start) < Duration::from_millis(1_500) {
            s.app.runtime.state_mut().user_activity();
            s.iterate_for(None, Duration::from_millis(10));
            inputs += 1;
        }
        let entries = s.journal.take();
        let resumes = entries.iter().filter(|e| **e == TtyEntry::ChainResume);
        // The panel's, the monitor's with it, and at one second.
        assert_eq!(resumes.count(), 3, "sleeps: {sleeps}, {inputs} inputs");
        assert_eq!(chains_made(&entries, MONITOR), 0, "the panel is lit");

        // It is on once KMS lets it.
        s.chain_of(MONITOR).fail_next_resumes(0);
        s.app.runtime.state_mut().user_activity();
        s.until_app("the monitor is on", |s| s.heads_on() == [MONITOR, PANEL]);
        s.end();
    }
}

/// The only monitor offers one mode, and is off for the idleness. KMS never powers its output on
/// again, but would drive a new one: that is made as the output was refused once more, and is on
/// and off from then on as any other.
#[test]
fn an_output_that_stays_off_is_made_anew_if_no_other_is_on() {
    let _slot = GpuSlot::acquire();
    let monitor = HeadFacts::read(small(dp2_connector(), 600, 360), None);
    let mut s = Session::start_heads(&[], LIMITS, vec![monitor]);
    s.until_no_flip_pending("the first frame is flipped");
    let is_wanted = |s: &Session| {
        let wishes = s.app.wishes.without_resort();
        let last_lit = format!("{:?}", s.app.last_lit);
        (wishes.desired(s.app.configured.heads()), last_lit)
    };
    let was_wanted = is_wanted(&s);
    let idles = |s: &mut Session| {
        s.app.runtime.state_mut().dpms_idle();
        s.until_app("the monitor is off", |s| s.heads_on().is_empty());
    };
    let resumes = |entries: &[TtyEntry]| {
        let resumes = entries.iter().filter(|e| **e == TtyEntry::ChainResume);
        resumes.count()
    };
    idles(&mut s);
    s.stays_off(MONITOR);
    s.journal.take();

    s.app.runtime.state_mut().user_activity();
    s.run_for(Duration::from_millis(900));
    let entries = s.journal.take();
    assert_eq!(resumes(&entries), 1, "it is asked again a second later");
    assert_eq!(chains_made(&entries, MONITOR), 0);
    assert_eq!(s.heads_on(), []);
    s.until_app("the monitor is on", |s| s.heads_on() == [MONITOR]);
    s.until_no_flip_pending("it shows an image");
    let entries = s.journal.take();
    assert_eq!(resumes(&entries), 1);
    assert_eq!(chains_made(&entries, MONITOR), 1);
    assert!(entries.contains(&TtyEntry::Queue { modeset: true }));
    assert!(entries.contains(&TtyEntry::Flip), "{entries:?}");
    assert_eq!(is_wanted(&s), was_wanted);

    idles(&mut s);
    s.app.runtime.state_mut().user_activity();
    s.until_app("the monitor is on", |s| s.heads_on() == [MONITOR]);
    let entries = s.journal.take();
    assert_eq!(resumes(&entries), 1);
    assert_eq!(chains_made(&entries, MONITOR), 0);
    s.end();
}

/// The monitor offers many modes, and it takes the device a while to refuse each. The loop has a
/// second for all else after it tried a few, counted from the last refusal.
#[test]
fn a_device_slow_to_refuse_leaves_the_loop_time_between_the_tries() {
    let _slot = GpuSlot::acquire();
    let mut monitor = small(dp2_connector(), 600, 360);
    let others = (1..14).map(|nth| mode_facts(600, 360, 60_000 - 1_000 * nth, false));
    monitor.modes.extend(others);
    let cfg = super::super::config(&[]);
    let journal = TtyJournal::new();
    let heads = vec![HeadFacts::read(monitor, None)];
    let (mut parts, validation) =
        super::super::parts_on(&cfg, LIMITS, &journal, DeviceState::new(), heads);
    let refused: Rc<RefCell<Option<Vec<MonoTime>>>> = Rc::default();
    let refuses = Rc::clone(&refused);
    parts.chains = super::super::chains_then(parts.chains, move |_, chain| {
        let mut refused = refuses.borrow_mut();
        let Some(refused) = refused.as_mut() else {
            return Ok(chain);
        };
        std::thread::sleep(Duration::from_millis(100));
        refused.push(MonotonicClock.now());
        Err(ScanoutError::Kms("not in this mode".into()))
    });
    let mut s = Session::from_parts(&cfg, parts, journal, validation);
    s.until_no_flip_pending("the first frame is flipped");
    s.app.runtime.state_mut().dpms_idle();
    s.until_app("the monitor is off", |s| s.heads_on().is_empty());
    s.stays_off(MONITOR);
    *refused.borrow_mut() = Some(Vec::new());

    s.app.runtime.state_mut().user_activity();
    let times = || refused.borrow().clone().expect("they are refused");
    for _ in 0..2 {
        let before = times().len();
        s.until_app("some are tried", |_| times().len() > before);
        let (tried, due) = (times(), s.app.retry.deadline().expect("more are owed"));
        let last = *tried.last().expect("one was tried");
        assert!(due.saturating_duration_since(last) >= Duration::from_secs(1));
        s.run_for(Duration::from_millis(700));
        assert_eq!(times().len(), tried.len(), "the loop has its time");
    }
    *refused.borrow_mut() = None;
    s.until_app("the monitor is on", |s| s.heads_on() == [MONITOR]);
    s.end();
}

/// The panel waits for file descriptors. By the time there are some, or after all the time that is
/// given it, KMS takes it in no mode but one that nobody asked for: it is lit in that one, whether
/// there was an input meanwhile or not.
#[test]
fn a_head_that_waited_for_files_is_lit_in_whatever_mode_it_takes() {
    let _slot = GpuSlot::acquire();
    for (input, in_vain) in [(true, false), (false, false), (false, true)] {
        let what = format!("an input: {input}, in vain: {in_vain}");
        let dir = tempfile::tempdir().expect("a directory");
        let out_of_fds = Rc::new(Cell::new(false));
        let mut s = Session::start_with_the_panel_alone(&dir, &out_of_fds);
        if input {
            s.app.runtime.state_mut().user_activity();
        }
        s.run_for(Duration::from_millis(1_500));
        assert_eq!(s.heads_on(), [], "{what}");
        if in_vain {
            s.waited_a_minute();
        }
        s.refuse_fast(false);
        let preferred = mode_facts(320, 240, 60_000, true);
        s.app.kms.refuse_chains_in(PANEL.0, preferred);
        out_of_fds.set(false);
        s.until_app(&format!("the panel is lit, {what}"), |s| {
            s.heads_on() == [PANEL]
        });
        assert_eq!(s.panel_refresh(), Some(50_000), "{what}");
        s.end();
    }
}

/// There are no file descriptors for long: once each way to light the panel was tried, that is all
/// until the next input.
#[test]
fn a_head_that_waited_in_vain_is_not_tried_for_ever() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let out_of_fds = Rc::new(Cell::new(false));
    let mut s = Session::start_with_the_panel_alone(&dir, &out_of_fds);
    s.waited_a_minute();
    s.run_for(Duration::from_millis(1_500));
    s.journal.take();
    s.run_for(Duration::from_millis(2_500));
    assert_eq!(chains_made(&s.journal.take(), PANEL), 0);
    assert_eq!(s.heads_on(), []);

    s.app.runtime.state_mut().user_activity();
    s.until_app("it waits again", |s| s.app.fd_retry.deadline().is_some());
    out_of_fds.set(false);
    s.until_app("the panel is lit", |s| s.heads_on() == [PANEL]);
    assert_eq!(s.panel_refresh(), Some(60_000));
    s.end();
}

/// The monitor over the closed lid does not wake. KMS never refused the panel under it: that is lit
/// at once, not only as the monitor is tried again.
#[test]
fn the_covered_panel_is_lit_as_the_monitor_does_not_wake() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start_laptop(&dir, "panel_off_when_lid_closed = true");
    s.turn_lid(true);
    s.app.runtime.state_mut().dpms_idle();
    s.until_app("the monitor is off", |s| s.heads_on().is_empty());

    s.stays_off(MONITOR);
    s.app.runtime.state_mut().user_activity();
    s.iterate(None);
    s.until_no_flip_pending("the wake is refused");
    assert_eq!(s.heads_on(), [PANEL]);
    s.end();
}

/// The panel was put off, and KMS refuses the monitor that came since. A client asks for the panel
/// just as the monitor is due to be tried again, for which the outputs are made anew.
#[test]
fn what_is_asked_goes_ahead_of_a_try_that_is_due() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start_laptop(&dir, "");
    let ask = |s: &mut Session, power| {
        let state = s.app.runtime.state_mut();
        let output = state.outputs.by_head(PANEL).expect("an output");
        state.request_output_power(output, PowerAsk::explicit(power));
    };
    s.replug(MONITOR, |s| {
        ask(s, Power::Off);
        s.until_app("the panel is off", |s| s.heads_on().is_empty());
        s.refuse_all_of(MONITOR);
    });
    s.app.runtime.state_mut().user_activity();
    s.iterate(None);
    assert!(s.app.retry.deadline().is_some(), "it is due before long");
    s.app.retry.wait();
    ask(&mut s, Power::On);
    s.until_app("the panel is on", |s| s.heads_on() == [PANEL]);
    s.end();
}

/// How often the scanout chain of `head` was made in `entries`.
fn chains_made(entries: &[TtyEntry], head: HeadId) -> usize {
    let is_its = |entry: &&TtyEntry| match entry {
        TtyEntry::CreateChain { connector, .. } => *connector == head.0,
        _ => false,
    };
    entries.iter().filter(is_its).count()
}

impl Session {
    /// KMS refuses to power `head` on, however often it is asked.
    fn stays_off(&mut self, head: HeadId) {
        self.chain_of(head).fail_next_resumes(u32::MAX);
    }

    /// The monitor goes over the closed lid as there are no file descriptors for the panel, which
    /// waits for them now.
    fn start_with_the_panel_alone(dir: &tempfile::TempDir, out_of_fds: &Rc<Cell<bool>>) -> Self {
        let lid = "panel_off_when_lid_closed = true";
        let mut s = Self::start_laptop_on(dir, lid, Vec::new(), None, out_of_fds);
        s.turn_lid(true);
        out_of_fds.set(true);
        s.unplug(MONITOR);
        s.until_app("the panel waits", |s| s.app.fd_retry.deadline().is_some());
        s
    }

    /// The panel waited for longer than heads are given.
    fn waited_a_minute(&mut self) {
        let start = self.app.runtime.now().since_origin() - Duration::from_secs(61);
        self.app
            .fd_retry
            .resumed(MonoTime::from_since_origin(start));
        self.until_app("it waits no longer", |s| {
            s.app.fd_retry.deadline().is_none()
        });
    }
}
