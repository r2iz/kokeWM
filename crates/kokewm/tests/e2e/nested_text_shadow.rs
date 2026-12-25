// SPDX-License-Identifier: GPL-3.0-or-later
//! The text shadow sample on a nested kokewm (m8-plan 3.1's e2e row; the smoke, J-8453): the
//! C# sample `policy/samples/ui-text-shadow` as a user's `[policy] source`, which the launcher
//! builds against the SDK and the default package and runs on the contract's stage 7.
//!
//! - A window that asks for server-side decorations gets the sample's dark bar, whose title
//!   glows blue on the host's screen (sway's output shows kokewm's composed frame), and
//!   `kokectl debug census` counts the masks' textures (`gpu.image.ui_text_shadow`).
//! - The host's pointer on the title mixes the glow toward gold (the sample's
//!   `TEXT_SHADOW_MIX` binding, kokeWM's to drive); away from it, the blue comes back.
//! - Neither kokewm nor the SDK refuses a command or a declaration of the sample's.
//!
//! The title is of the bundled test fonts (`--font-dir`); the cascade puts the window's frame
//! at the output's top left, and the test finds its client through the client's pointer.

use std::time::Duration;

use kokewm_core::testkit::client::{ClientToplevel, DecorationMode};

use crate::artifacts::Artifacts;
use crate::image::{Rect, RgbImage};
use crate::nested_policy::{CsPolicy, HELLO, UI_DRIVE_LOG, expect_ui_taken};
use crate::policy_source::{self, Source, repository_file};
use crate::screen;
use crate::shell_ipc::Ipc;
use crate::sway::STILL_ANIMATIONS;

/// The sample, from the repository's root.
const SAMPLE: &str = "policy/samples/ui-text-shadow/UiTextShadow.cs";
/// The test window's title, size and app id.
const TITLE: &str = "kokeWM text shadows";
const WINDOW: (i32, i32) = (400, 300);
const APP_ID: &str = "kokewm-e2e-shadow";
/// The sample's bar's height, logical px (the host's output is of scale 1).
const BAR: f64 = 30.0;
/// The census kind of the masks' textures.
const MASKS: &str = "gpu.image.ui_text_shadow";
/// Where the pointer looks for the window's client first, and where it is away from it.
const FIND_AT: (f64, f64) = (80.0, 120.0);
const AWAY: (f64, f64) = (1700.0, 900.0);
/// How many pixels of the glow's color the title shows at the least (it has thousands), and
/// of its gold.
const GLOWING: usize = 300;
const GOLDEN: usize = 100;
/// How far right of the client's left the pointer goes on the title (whose box takes the bar's
/// room up to the app id's label, about 190 px): the mix is about 0.9 there.
const ON_TITLE: f64 = 120.0;
const SCREEN_TIMEOUT: Duration = Duration::from_secs(10);

/// The glow's blue added over the dark bar (#202428F0 over black: blue 8 above red): the
/// glow's mask above about 0.1, or 0.2 without the focus. The sum is not capped at 255, so
/// that white (the client's buffer) and grey are neither blue nor gold.
fn blue([r, _, b]: [u8; 3]) -> bool {
    b > 50 && u16::from(b) >= u16::from(r) + 20
}

/// The glow mixed toward gold (#FFC040FF): more red than blue, its mask above about 0.2.
fn gold([r, _, b]: [u8; 3]) -> bool {
    r > 80 && u16::from(r) >= u16::from(b) + 25
}

fn everywhere(image: &RgbImage) -> Rect {
    Rect {
        x: 0,
        y: 0,
        w: image.width(),
        h: image.height(),
    }
}

/// Waits until the host's screen `shows` what `what` says, keeping the last capture as
/// `<name>.ppm` if it does not.
fn expect_screen(p: &CsPolicy, what: &str, name: &str, shows: impl FnMut(&RgbImage) -> bool) {
    if let Err(last) = screen::wait_until(&p.s.sway, SCREEN_TIMEOUT, shows) {
        p.s.artifacts.write(&format!("{name}.ppm"), last.to_ppm());
        panic!("{what}: see {}", p.s.artifacts.dir().display());
    }
}

/// Moves the host's pointer to `at`.
fn pointer_to(p: &mut CsPolicy, at: (f64, f64)) {
    p.s.sway.input().pointer_at(at.0, at.1).expect("a motion");
}

/// Where `window`'s client's top left is on the host's output: the pointer at [`FIND_AT`],
/// less where the client says it is.
fn client_origin(p: &mut CsPolicy, window: ClientToplevel) -> (f64, f64) {
    pointer_to(p, FIND_AT);
    let mut local = (0.0, 0.0);
    p.c.until("the pointer is on the window", |c| {
        c.pointer_position().is_some_and(|(on, at)| {
            local = at;
            on == Some(window)
        })
    });
    (FIND_AT.0 - local.0, FIND_AT.1 - local.1)
}

#[test]
fn nested_text_shadow_sample() {
    let artifacts = Artifacts::new("nested_text_shadow_sample");
    let sample = repository_file(SAMPLE);
    let setup = Source {
        files: &[("UiTextShadow.cs", &sample)],
        state: None,
        cache: None,
        animations: STILL_ANIMATIONS,
        args: &[],
    };
    let (mut p, _state) = policy_source::start_logging(artifacts, &setup, UI_DRIVE_LOG);
    assert_eq!(
        p.count(|l| l.contains(HELLO) && l.contains(" version=7")),
        1,
        "kokeWM chose stage 7"
    );
    let window = p.c.map_with(WINDOW, |c, t| {
        c.decorate(t, Some(DecorationMode::Server))
            .expect("kokewm offers xdg-decoration");
        c.set_title(t, TITLE).expect("a title");
        c.set_app_id(t, APP_ID).expect("an app id");
    });
    let origin = client_origin(&mut p, window);
    pointer_to(&mut p, AWAY);
    expect_screen(&p, "the title glows blue", "glow", |s| {
        s.count_where(everywhere(s), blue) >= GLOWING && s.count_where(everywhere(s), gold) == 0
    });
    let ipc = Ipc::of(p.s.sway.runtime_dir(), &p.s.kokewm);
    assert!(
        ipc.kind(MASKS).count >= 1,
        "the census counts the masks' textures: {:?}",
        ipc.kind(MASKS)
    );

    pointer_to(&mut p, (origin.0 + ON_TITLE, origin.1 - BAR / 2.0));
    expect_screen(&p, "the pointer mixes the glow toward gold", "gold", |s| {
        s.count_where(everywhere(s), gold) >= GOLDEN
    });
    pointer_to(&mut p, AWAY);
    expect_screen(&p, "the blue comes back", "blue-again", |s| {
        s.count_where(everywhere(s), blue) >= GLOWING && s.count_where(everywhere(s), gold) == 0
    });
    expect_ui_taken(&p);
    p.s.close_from_host();
}
