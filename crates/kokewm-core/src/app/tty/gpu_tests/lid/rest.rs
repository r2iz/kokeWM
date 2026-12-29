// SPDX-License-Identifier: GPL-3.0-or-later
//! While the user is away, or the machine is about to sleep, a head that is to show the desktop
//! only now is off as the others are (ADR-019 decision 5).

use super::*;

const COVERS: &str = "panel_off_when_lid_closed = true";

/// Why the heads are off.
const RESTS: [&str; 2] = ["idle", "asleep"];

impl Session {
    fn rest(&mut self, why: &str) {
        if why == "idle" {
            self.app.runtime.state_mut().dpms_idle();
            self.until_app("the heads are off", |s| s.heads_on().is_empty());
        } else {
            self.every_head_to_sleep();
        }
    }

    fn end_rest(&mut self, why: &str) {
        if why == "idle" {
            self.app.runtime.state_mut().user_activity();
        } else {
            self.app.runtime.state_mut().resumed_from_sleep();
        }
    }

    /// Nothing comes on in a while.
    fn stays_dark(&mut self, what: &str) {
        for _ in 0..20 {
            self.iterate_for(None, Duration::from_millis(10));
            assert_eq!(self.heads_on(), [], "{what}");
        }
    }

    fn reload(&mut self) {
        (self.app.runtime.state_mut().reload_config()).expect("reloaded");
    }
}

/// The covered panel takes over from the monitor, which `outputs.toml` turns off.
#[test]
fn a_panel_that_takes_over_in_a_rest_is_off_until_it_ends() {
    let _slot = GpuSlot::acquire();
    for why in RESTS {
        let dir = tempfile::tempdir().expect("a directory");
        let mut s = Session::start_laptop(&dir, COVERS);
        s.turn_lid(true);
        s.rest(why);
        let off = "[[output]]\nmatch = { connector = \"DP-2\" }\nenabled = false\n";
        std::fs::write(dir.path().join("outputs.toml"), off).expect("written");
        s.reload();
        s.stays_dark(why);
        assert!(s.app.shown.enabled(MONITOR).is_none(), "{why}");
        s.end_rest(why);
        s.until_app("the panel is on", |s| s.heads_on() == [PANEL]);
        s.end();
    }
}

/// The lid's switch goes, and covers the panel no more.
#[test]
fn a_panel_uncovered_in_a_rest_is_off_until_it_ends() {
    let _slot = GpuSlot::acquire();
    for why in RESTS {
        let dir = tempfile::tempdir().expect("a directory");
        let mut s = Session::start_laptop(&dir, COVERS);
        s.turn_lid(true);
        s.rest(why);
        s.app.input.devices.removed(LID);
        s.stays_dark(why);
        s.end_rest(why);
        s.until_app("both are on", |s| s.heads_on() == [MONITOR, PANEL]);
        s.end();
    }
}

/// The monitor mirrors the panel, and shows the desktop itself once the lid covers that.
#[test]
fn a_mirror_that_takes_over_in_a_rest_is_off_until_it_ends() {
    let _slot = GpuSlot::acquire();
    for why in RESTS {
        let dir = tempfile::tempdir().expect("a directory");
        let mirror = "[[output]]\nmatch = { connector = \"DP-2\" }\nmirror = \"eDP-1\"\n";
        std::fs::write(dir.path().join("outputs.toml"), mirror).expect("written");
        let mut s = Session::start_laptop(&dir, COVERS);
        s.rest(why);
        s.turn_lid(true);
        s.stays_dark(why);
        s.end_rest(why);
        s.until_app("the monitor is on", |s| s.heads_on() == [MONITOR]);
        assert!(
            s.app
                .shown
                .enabled(MONITOR)
                .is_some_and(|o| o.is_laid_out())
        );
        s.end();
    }
}

#[test]
fn a_monitor_plugged_in_a_rest_is_off_until_it_ends() {
    let _slot = GpuSlot::acquire();
    for why in RESTS {
        let dir = tempfile::tempdir().expect("a directory");
        let mut s = Session::start_laptop_and(&dir, "", vec![unplugged_other()]);
        s.rest(why);
        s.plugged(OTHER);
        s.stays_dark(why);
        s.end_rest(why);
        s.until_app("all are on", |s| s.heads_on() == [MONITOR, PANEL, OTHER]);
        s.end();
    }
}

/// A head let on by its name is on, and so is the panel the lid opens over: the others rest on.
#[test]
fn what_is_asked_on_in_a_rest_is_on() {
    let _slot = GpuSlot::acquire();
    for why in RESTS {
        let dir = tempfile::tempdir().expect("a directory");
        let mut s = Session::start_laptop_and(&dir, COVERS, vec![unplugged_other()]);
        s.rest(why);
        s.power(Some(MONITOR), true);
        assert_eq!(s.heads_on(), [MONITOR], "{why}");
        s.plugged(OTHER);
        s.run_for(Duration::from_millis(200));
        assert_eq!(s.heads_on(), [MONITOR], "{why}");
        s.end_rest(why);
        s.until_app("all are on", |s| s.heads_on() == [MONITOR, PANEL, OTHER]);
        s.end();
    }
}

/// A change of the heads that are off is refused, but only once KMS has let go of one: that one is
/// driven again, and as dark as it was.
#[test]
fn a_change_kms_refuses_in_the_dark_lights_nothing() {
    let _slot = GpuSlot::acquire();
    for why in ["idle", "asleep", "all put off"] {
        let dir = tempfile::tempdir().expect("a directory");
        let mut s = Session::start_laptop(&dir, "");
        s.refuse_fast(false);
        if why == "all put off" {
            s.power(None, false);
        } else {
            s.rest(why);
        }
        let change = "[[output]]\nmatch = { connector = \"DP-2\" }\nenabled = false\n\
             [[output]]\nmatch = { connector = \"eDP-1\" }\nmode = \"320x240@120\"\n";
        std::fs::write(dir.path().join("outputs.toml"), change).expect("written");
        s.reload();
        s.stays_dark(why);
        assert!(s.app.shown.enabled(MONITOR).is_some(), "{why}: refused");
        if why == "all put off" {
            s.power(None, true);
        } else {
            s.end_rest(why);
        }
        s.until_app("both are on", |s| s.heads_on() == [MONITOR, PANEL]);
        s.end();
    }
}
