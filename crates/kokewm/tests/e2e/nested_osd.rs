// SPDX-License-Identifier: GPL-3.0-or-later
//! The on-screen display sample on a nested kokewm, from `kokectl` to the screen (ADR-047): the
//! C# sample `policy/samples/ui-osd` as a user's `[policy] source`, which the launcher builds
//! against the SDK and runs on the contract's stage 8.
//!
//! - Nothing of it shows until `kokectl policy message volume LEVEL`; then its bar is on the
//!   host's screen (sway's output shows kokewm's composed frame), as long as the level is, and
//!   goes by itself.
//! - A name the policy does not take, and a body that is no level, show nothing and are no error;
//!   a name kokeWM does not take is one.
//! - Neither kokewm nor the SDK refuses a command of the sample's.

use std::time::Duration;

use crate::artifacts::Artifacts;
use crate::image::{Rect, RgbImage};
use crate::nested_kokectl_shell::{done, kokectl};
use crate::nested_policy::{CsPolicy, HELLO, UI_DRIVE_LOG, expect_ui_taken};
use crate::policy_source::{self, Source, repository_file};
use crate::screen;
use crate::sway::STILL_ANIMATIONS;

/// The sample, from the repository's root.
const SAMPLE: &str = "policy/samples/ui-osd/UiOsd.cs";
const SCREEN_TIMEOUT: Duration = Duration::from_secs(15);
/// How long the screen is looked at for something that must not show.
const QUIET: Duration = Duration::from_millis(700);

/// How many pixels of the host's screen are of the sample's bar (#4ADE80FF; the host's output
/// is of scale 1).
fn bar(image: &RgbImage) -> usize {
    let whole = Rect {
        x: 0,
        y: 0,
        w: image.width(),
        h: image.height(),
    };
    image.count_where(whole, |got| {
        got.iter()
            .zip([0x4a, 0xde, 0x80])
            .all(|(got, want)| got.abs_diff(want) <= 4)
    })
}

/// Waits until the host's screen `shows` what `what` says, keeping the last capture as
/// `<name>.ppm` if it does not.
fn expect_screen(p: &CsPolicy, what: &str, name: &str, shows: impl FnMut(&RgbImage) -> bool) {
    if let Err(last) = screen::wait_until(&p.s.sway, SCREEN_TIMEOUT, shows) {
        p.s.artifacts.write(&format!("{name}.ppm"), last.to_ppm());
        panic!("{what}: see {}", p.s.artifacts.dir().display());
    }
}

/// Says volume `level` until the bar on the host's screen has about `area` pixels.
fn says(p: &CsPolicy, level: &str, area: usize, name: &str) {
    done(&p.s, &["policy", "message", "volume", level]);
    expect_screen(p, &format!("a bar of {level}"), name, |s| {
        let shown = bar(s).abs_diff(area) <= area / 10;
        if !shown {
            // It goes by itself while the captures are taken: said again, it stays.
            done(&p.s, &["policy", "message", "volume", level]);
        }
        shown
    });
}

#[test]
fn nested_osd_sample() {
    let artifacts = Artifacts::new("nested_osd_sample");
    let sample = repository_file(SAMPLE);
    let setup = Source {
        files: &[("UiOsd.cs", &sample)],
        state: None,
        cache: None,
        animations: STILL_ANIMATIONS,
        args: &[],
    };
    let (mut p, _state) = policy_source::start_logging(artifacts, &setup, UI_DRIVE_LOG);
    assert_eq!(
        p.count(|l| l.contains(HELLO) && l.contains(" version=8")),
        1,
        "kokeWM chose stage 8"
    );
    done(&p.s, &["policy", "message", "weather", "42"]);
    done(&p.s, &["policy", "message", "volume", "loud"]);
    std::thread::sleep(QUIET);
    assert_eq!(bar(&screen::capture(&p.s.sway)), 0, "nothing of it shows");

    // The bar's track is what the box (320 less its padding, 40) leaves of the name (48), the
    // number (44) and the gaps between the three (14 each): 160 by 8.
    says(&p, "50", 160 * 8 / 2, "half");
    says(&p, "100%", 160 * 8, "whole");
    expect_screen(&p, "it goes by itself", "gone", |s| bar(s) == 0);

    let refused = kokectl(&p.s, &["policy", "message", "two\nlines", "42"]);
    assert_ne!(refused.status.code(), Some(0), "no name");
    expect_ui_taken(&p);
    p.s.close_from_host();
}
