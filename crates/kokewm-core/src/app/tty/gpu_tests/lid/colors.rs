// SPDX-License-Identifier: GPL-3.0-or-later
//! What the panel shows as the lid opens over it: the HDR it was wanted in, its own LUT, and no
//! gamma ramp of before.

use koke_gpu::testing::GpuTestEnv;

use super::super::correction::BLACK;
use super::super::heads::edid;
use super::super::ramps::SIZE;
use super::*;
use crate::app::control::BackendControl as _;
use crate::backend::tty::lease::LeaseKms as _;
use crate::output::configure::DesiredColor;
use crate::testkit::client::{GammaEvent, LeaseAnswer, TestClient};
use crate::testkit::fake_color_kms::dp2;
use crate::testkit::through_lut::strong;
use crate::testkit::tty_journal::TtyEntry;

/// A laptop whose panel can show HDR, with `profile` as its profile.
fn hdr_laptop(dir: &tempfile::TempDir, profile: &str) -> Session {
    let text = format!("[[output]]\nmatch = {{ connector = \"eDP-1\" }}\n{profile}\n");
    std::fs::write(dir.path().join("outputs.toml"), text).expect("written");
    let outputs = "panel_off_when_lid_closed = true";
    let edid = edid("DP-2");
    Session::start_laptop_on(dir, outputs, Vec::new(), Some(&edid), &Rc::default())
}

/// The panel is driven anew as the lid opens, in HDR, and kept off: that is no refusal of HDR.
#[test]
fn a_panel_put_off_before_the_lid_closed_is_in_hdr_once_it_is_on() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = hdr_laptop(&dir, "hdr = true");
    assert!(s.shows_hdr(PANEL).0);
    s.power(Some(PANEL), false);
    s.turn_lid(true);
    s.turn_lid(false);
    s.power(Some(PANEL), true);

    assert!(s.shows_hdr(PANEL).0);
    for told in [&s.app.shown, &s.app.desired] {
        let color = told.get(PANEL).expect("the panel").color;
        assert!(matches!(color, DesiredColor::Hdr(_)), "{color:?}");
    }
    s.end();
}

/// The panel cannot be lit in the mode it is wanted in for SDR, and is the last head left: the
/// mode it is lit in instead is SDR's alone.
#[test]
fn the_mode_sdr_fell_back_to_leaves_hdr_the_mode_of_its_own() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let modes = "mode = \"320x240@120\"\nhdr_mode = \"320x240@50\"";
    let mut s = hdr_laptop(&dir, modes);
    s.turn_lid(true);
    s.refuse_fast(false);
    s.unplugged(MONITOR);
    assert_eq!(s.panel_refresh(), Some(60_000), "instead of 120 Hz");

    for (hdr, refresh) in [(true, 50_000), (false, 60_000)] {
        let change = OutputChange {
            output: "eDP-1".into(),
            settings: OutputSettings {
                hdr: Some(hdr),
                ..OutputSettings::default()
            },
            save: false,
        };
        s.app.change_output(&change).expect("the color changes");
        s.until_app("it shows the color", |s| s.shows_hdr(PANEL).0 == hdr);
        assert_eq!(s.panel_refresh(), Some(refresh), "HDR: {hdr}");
    }
    s.end();
}

/// The panel showed HDR by itself, and cannot be lit in the mode asked of it since: it is lit as
/// the last head, in SDR, and may show HDR by itself again.
#[test]
fn a_refused_panel_that_was_in_hdr_by_itself_is_not_kept_in_hdr() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = hdr_laptop(&dir, "auto_hdr = true");
    let panel = s.app.identity_of(PANEL).expect("the panel");
    let wishes = s.app.wishes.request_auto_hdr(&panel);
    assert!(s.app.want(wishes).expect("it is configured").is_empty());
    s.until_app("the panel is in HDR", |s| s.shows_hdr(PANEL).0);
    s.turn_lid(true);
    s.change_heads(&[(PANEL, in_fast())]);
    s.refuse_fast(false);
    s.turn_lid(false);
    s.unplug(MONITOR);

    s.until_app("the panel is lit", |s| s.heads_on() == [PANEL]);
    assert_eq!(s.panel_refresh(), Some(60_000));
    assert!(!s.shows_hdr(PANEL).0);
    assert!(s.app.wishes.allows_auto_hdr(&panel), "it may be again");
    s.end();
}

/// The video that had the panel in HDR by itself is not seen on it once the lid opens.
#[test]
fn a_panel_that_was_in_hdr_by_itself_lights_in_sdr_as_the_lid_opens() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = hdr_laptop(&dir, "auto_hdr = true");
    let panel = s.app.identity_of(PANEL).expect("the panel");
    s.app.wishes = s.app.wishes.request_auto_hdr(&panel);
    assert!(s.app.wishes.owns_hdr(&panel));
    s.turn_lid(true);
    s.turn_lid(false);

    s.until_app("the panel is lit", |s| s.heads_on().contains(&PANEL));
    assert!(!s.shows_hdr(PANEL).0);
    assert!(s.app.wishes.allows_auto_hdr(&panel), "it may be again");
    s.end();
}

/// The control of the ramp ends with the output, and the panel's first frame is corrected.
#[test]
fn the_panel_lights_through_its_lut_without_the_ramp_of_before_as_the_lid_opens() {
    let env = GpuTestEnv::new(
        "the_panel_lights_through_its_lut_without_the_ramp_of_before_as_the_lid_opens",
    );
    let second = env.second_device();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start_laptop(&dir, "panel_off_when_lid_closed = true");
    let mut client = s.connect();
    s.show_through(PANEL, Some(strong()));
    let crtc = s.driven()[&PANEL].1;
    let control = s.gamma_control(&mut client, "eDP-1");
    s.set_and_show(&mut client, control, 30_000, crtc);
    s.turn_lid(true);
    s.until(&mut client, "the control fails", |_, c| {
        c.gamma_events(control) == [SIZE, GammaEvent::Failed]
    });
    assert_eq!(s.blue_on(crtc), None);

    s.turn_lid(false);
    let blacks = s.blacks_until(&mut client, PANEL, &second, |s| {
        let panel = s.app.heads.get(PANEL).expect("the panel");
        !panel.output.presenter().flip_pending()
    });
    assert!(!blacks.is_empty());
    assert!(blacks.iter().all(|&black| black == BLACK), "{blacks:?}");
    let crtc = s.driven()[&PANEL].1;
    assert_eq!(s.blue_on(crtc), None);
    s.learn_of_outputs(&mut client);
    let control = s.gamma_control(&mut client, "eDP-1");
    s.set_and_show(&mut client, control, 40_000, crtc);
    s.until_no_flip_pending("the heads are idle");
    s.end();
}

/// KMS powers the panel, the only head, on no more, and its output is made anew: so are its colors,
/// as those of any other that comes.
#[test]
fn a_panel_made_anew_as_it_stays_off_lights_through_its_lut_without_the_ramp_of_before() {
    let env = GpuTestEnv::new(
        "a_panel_made_anew_as_it_stays_off_lights_through_its_lut_without_the_ramp_of_before",
    );
    let second = env.second_device();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start_laptop(&dir, "");
    s.unplug(MONITOR);
    s.until_app("the panel is alone", |s| s.heads_on() == [PANEL]);
    let mut client = s.connect();
    s.show_through(PANEL, Some(strong()));
    let crtc = s.driven()[&PANEL].1;
    let control = s.gamma_control(&mut client, "eDP-1");
    s.set_and_show(&mut client, control, 30_000, crtc);
    s.app.runtime.state_mut().dpms_idle();
    s.until(&mut client, "the panel is off", |s, _| {
        s.heads_on().is_empty()
    });
    s.chain_of(PANEL).fail_next_resumes(u32::MAX);

    s.app.runtime.state_mut().user_activity();
    let blacks = s.blacks_until(&mut client, PANEL, &second, |s| {
        let shows = |s: &Session| {
            let panel = s.app.heads.get(PANEL).expect("the panel");
            !panel.output.presenter().flip_pending()
        };
        s.heads_on() == [PANEL] && shows(s)
    });

    assert!(!blacks.is_empty());
    assert!(blacks.iter().all(|&black| black == BLACK), "{blacks:?}");
    assert_eq!(client.gamma_events(control), [SIZE, GammaEvent::Failed]);
    let crtc = s.driven()[&PANEL].1;
    assert_eq!(s.blue_on(crtc), None);
    s.learn_of_outputs(&mut client);
    let control = s.gamma_control(&mut client, "eDP-1");
    s.set_and_show(&mut client, control, 40_000, crtc);
    s.until_no_flip_pending("the panel is idle");
    s.end();
}

/// A laptop with `more` beside, whose panel left its gamma ramp on its CRTC:
/// KMS did not take it off as the lid closed.
fn with_a_ramp_left(
    dir: &tempfile::TempDir,
    more: Vec<ConnectorFacts>,
) -> (Session, TestClient, u32) {
    let mut s = Session::start_laptop_and(dir, "panel_off_when_lid_closed = true", more);
    let mut client = s.connect();
    let crtc = s.driven()[&PANEL].1;
    let control = s.gamma_control(&mut client, "eDP-1");
    s.set_and_show(&mut client, control, 30_000, crtc);
    let kms = s.app.kms.color_kms();
    kms.borrow_mut().needs_modeset(dp2::GAMMA_LUT, true);
    s.turn_lid(true);
    assert_eq!(s.blue_on(crtc), Some(30_000), "KMS did not take it off");
    kms.borrow_mut().needs_modeset(dp2::GAMMA_LUT, false);
    (s, client, crtc)
}

/// HDMI-A-2, which only the panel's CRTC can drive.
fn on_the_panels_crtc() -> ConnectorFacts {
    ConnectorFacts {
        possible_crtcs: Vec::from_iter(dp4_connector().current_crtc),
        ..small(hdmi_a2_connector(), 320, 240)
    }
}

/// kokeWM goes to another VT: whether it takes a ramp off a CRTC for that.
fn leaving_takes_a_ramp_off(s: &mut Session) -> bool {
    let _ = s.journal.take();
    s.app.switch_vt(3).expect("the seat switches");
    let withdrawn = |entry: &TtyEntry| matches!(entry, TtyEntry::RampWithdrawn { .. });
    s.journal.entries().iter().any(withdrawn)
}

/// It goes before kokeWM gives the VT away.
#[test]
fn a_ramp_left_on_the_covered_panels_crtc_goes_with_the_vt() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let (mut s, mut client, crtc) = with_a_ramp_left(&dir, Vec::new());
    assert!(leaving_takes_a_ramp_off(&mut s));
    assert_eq!(s.blue_on(crtc), None);
    s.settle(&mut client);
    s.end();
}

/// Another head has that CRTC since, and put its own color there: nothing is left to take off,
/// and a commit could wait for that head's flip.
#[test]
fn a_ramp_left_by_a_covered_panel_is_no_matter_of_the_head_that_has_its_crtc_now() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let other = ConnectorFacts {
        connected: false,
        ..on_the_panels_crtc()
    };
    let (mut s, _client, crtc) = with_a_ramp_left(&dir, vec![other]);
    s.app.kms.set_connected(OTHER.0, true);
    s.udev.connectors_changed();
    s.until_app("the other is lit", |s| s.heads_on().contains(&OTHER));
    assert_eq!(s.driven()[&OTHER].1, crtc);
    assert_eq!(s.blue_on(crtc), None, "with its color");
    assert!(!leaving_takes_a_ramp_off(&mut s), "a commit on its CRTC");
    s.until_no_flip_pending("the heads are idle");
    s.end();
}

/// A client has that CRTC for its headset since: what is on it is the client's.
#[test]
fn a_ramp_left_by_a_covered_panel_is_no_matter_of_the_client_that_leases_its_crtc() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let headset = ConnectorFacts {
        non_desktop: true,
        ..on_the_panels_crtc()
    };
    let (mut s, mut client, crtc) = with_a_ramp_left(&dir, vec![headset]);
    let lease = s.leases(&mut client, 0);
    assert_eq!(client.lease_answers(lease), [LeaseAnswer::Granted]);
    assert!(s.app.kms.leased_crtcs().contains(&crtc));
    assert!(!leaving_takes_a_ramp_off(&mut s), "a commit on its CRTC");
    s.settle(&mut client);
    s.end();
}
