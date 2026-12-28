// SPDX-License-Identifier: GPL-3.0-or-later
//! Nothing is lit, though nobody asked for that: KMS refuses what is to be, and other ways to light
//! a head are tried until one does (ADR-049 decision 10).

use super::*;
use crate::output::configure::Power;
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

        // It is on once KMS lets it.
        s.chain_of(MONITOR).fail_next_resumes(0);
        s.app.runtime.state_mut().user_activity();
        s.until_app("the monitor is on", |s| s.heads_on() == [MONITOR, PANEL]);
        s.end();
    }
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

impl Session {
    /// KMS refuses to power `head` on, however often it is asked.
    fn stays_off(&mut self, head: HeadId) {
        self.chain_of(head).fail_next_resumes(u32::MAX);
    }
}
