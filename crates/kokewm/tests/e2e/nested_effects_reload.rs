// SPDX-License-Identifier: GPL-3.0-or-later
//! A hot reload of a policy's declared effects in a nested session (m7-plan 4.9, J-6110: the
//! full tier's): the policy's source (C#, built by the launcher) declares an opening effect of
//! its own whose duration is in its body, and the user saves it with another duration while a
//! window opens.
//!
//! What an effect runs on shows in `kokectl effects status`: the CPU watch's windows (pass
//! `cpu`) name each declaration it measured over the last two seconds with its revision
//! (`effect 1 r2`), and an opening's frames enter its revision's window while it runs.
//!
//! What an effect draws shows on the host's screen: the effect binds the window's opacity to
//! its driven alpha, and the test client's windows are white, so a window mid-opening shows
//! hardly a white pixel (alpha below 0.94) yet differs from the screen before it, and a
//! window whose opening ended is white. The cascade's step ([`CASCADE`]) keeps each window in a
//! square of its own.
//!
//! - `nested_hot_reload_effects`: a window opens on the first revision (an opening of 117 s,
//!   [`long`], translucent until its last 5 s); the save of an opening of 4.4 s ([`SHORT`]) is
//!   built and its batch declares the effect again (a new revision) while that opening runs,
//!   which goes on on its revision after the batch (its alpha still rises on the screen: the
//!   watch's windows stand still while nothing is drawn, so they cannot tell).
//!   The next window opens on the new revision, translucent while its opening runs, and its
//!   opening ends (its frames leave the watch's window, and it is white) while the first
//!   one's still runs and is still translucent: the saved duration and look took effect on
//!   the next window, not on the running one. A save that does not compile changes nothing: a
//!   window opened after it runs the saved revision again, and no batch resets the
//!   declarations. Should a step outlast the first opening (a save built in over a minute and
//!   a half), the test fails naming the run as load-bound (AU-T-2).

use std::collections::BTreeMap;
use std::fs;
use std::time::Duration;

use crate::artifacts::Artifacts;
use crate::deadline::{Deadline, poll};
use crate::image::{Rect, RgbImage};
use crate::nested_policy::{CsPolicy, WINDOW};
use crate::policy_source::{self, Source};
use crate::screen;
use crate::shell_ipc::Ipc;

/// The first revision's opening ([`LONG_RUNS`]): 0.3 within 2 s, then 22 segments of 5 s (a
/// segment lasts 5 s at most, and a motion holds 32) that keep it below 0.53, then 1 over the
/// last 5 s. It runs, translucent, through the save's build and the next window's opening even
/// when each of those steps takes most of [`STEP`] (AU-T-2).
fn long() -> String {
    let mut segments = vec!["new EffectSegment(0.3, TimeSpan.FromMilliseconds(2000))".to_owned()];
    segments.extend((1..=22).map(|i| {
        format!(
            "new EffectSegment({:.2}, TimeSpan.FromMilliseconds(5000))",
            0.3 + 0.01 * f64::from(i)
        )
    }));
    segments.push("new EffectSegment(1.0, TimeSpan.FromMilliseconds(5000))".to_owned());
    format!("EffectMotion.Segments({})", segments.join(", "))
}
/// How long [`long`]'s opening runs.
const LONG_RUNS: Duration = Duration::from_secs(117);
/// The saved revision's opening: below 0.5 for 4 s, then 1 within 400 ms.
const SHORT: &str = "EffectMotion.Segments(\
                     new EffectSegment(0.5, TimeSpan.FromMilliseconds(4000)), \
                     new EffectSegment(1.0, TimeSpan.FromMilliseconds(400)))";
/// How far right and down the cascade puts each new window, in pixels (logical, at scale 1):
/// more than a window and its decoration, so that the `n`-th window lies in [`square`]`(n)`.
const CASCADE: u32 = 300;
/// How long the screen may take to show a window's look: within the saved revision's 4 s
/// below 0.5 for a window mid-opening.
const LOOK: Duration = Duration::from_secs(4);
/// config.toml's animations: none of kokewm's own at the start.
const ANIMATED: &str = "\n[animations]\nstartup = \"none\"\nlayer_fade = \"none\"\n";
/// kokewm's lines the session waits on: the policy's batches and the decorations'.
const LOG: &str = "info,kokewm_core::app::policy=debug,kokewm_core::app::ui=debug";
/// What kokewm logs (info) of each batch of the host's that resets the declarations.
const RESET: &str = "the policy host reset its declarations";
/// How long a step may take on a loaded machine (a build of the launcher's, a window's
/// opening seen by the watch).
const STEP: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(20);
/// The policy's file in its configuration's `policy/`.
const FILE: &str = "ReloadedOpenings.cs";

/// The policy: the default decoration, the cascade of step [`CASCADE`], and an opening effect
/// (1) whose alpha moves by `motion` (C#) and is the window's opacity, which the rule of OPEN
/// runs.
fn source(motion: &str) -> String {
    format!(
        r#"// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Defaults;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Effects;

namespace Koke.Policy.E2e;

public static class ReloadedOpenings
{{
    sealed class Opening : WindowEffect
    {{
        public Opening() : base(EffectKinds.Open) {{ }}

        protected override EffectSpec Build(EffectContext e)
        {{
            var alpha = new EffectValue(EffectProp.Opacity, 0.0, 1.0)
            {{
                Motion = {motion},
            }};
            return new EffectSpec {{ Values = {{ alpha }}, Opacity = alpha.Current }};
        }}
    }}

    [PolicyEntry]
    public static IPolicy Create(PolicyContext context)
    {{
        var policy = new PolicyBuilder(context).Place(Placement.Cascade({CASCADE})).WithoutDefaultPackage();
        if (context.ProtocolVersion >= 3)
            policy.Decorate(new DefaultDecoration());
        if (context.ProtocolVersion >= 4)
            policy.Effects(new Opening())
                .Animate(AnimationTrigger.Open, Transition.Fade(TimeSpan.FromMilliseconds(400)) with {{ UserEffect = new EffectId(1) }});
        return policy.Build();
    }}
}}
"#
    )
}

/// The square of the screen the `n`-th window (0 first) and its decoration lie in.
fn square(n: u32) -> Rect {
    Rect {
        x: CASCADE * n,
        y: CASCADE * n,
        w: CASCADE,
        h: CASCADE,
    }
}

/// The pixels of a window's client area.
const AREA: usize = WINDOW.0 as usize * WINDOW.1 as usize;

fn white([r, g, b]: [u8; 3]) -> bool {
    r > 240 && g > 240 && b > 240
}

/// Whether `screen` shows the `n`-th window opaque: half its area at least is white.
fn opaque(screen: &RgbImage, n: u32) -> bool {
    screen.count_where(square(n), white) >= AREA / 2
}

/// Whether `screen` shows the `n`-th window translucent: hardly a white pixel in its square
/// (its alpha is below 0.94; the pointer's image may be there), yet half its area at least
/// differs from `empty`, the screen before any window.
fn translucent(screen: &RgbImage, empty: &RgbImage, n: u32) -> bool {
    let at = square(n);
    let mut changed = 0;
    for y in at.y..at.y + at.h {
        for x in at.x..at.x + at.w {
            changed += usize::from(screen.pixel(x, y) != empty.pixel(x, y));
        }
    }
    screen.count_where(at, white) < AREA / 20 && changed >= AREA / 2
}

/// The `n`-th window's level on `screen`: the red value most of its square's pixels that differ
/// from `empty` show (a white window's, scaled by its alpha over the black screen); 0 when none
/// differs.
fn level(screen: &RgbImage, empty: &RgbImage, n: u32) -> u8 {
    let at = square(n);
    let mut counts = [0usize; 256];
    for y in at.y..at.y + at.h {
        for x in at.x..at.x + at.w {
            let pixel = screen.pixel(x, y);
            if pixel != empty.pixel(x, y) {
                counts[usize::from(pixel[0])] += 1;
            }
        }
    }
    (0..=255u8)
        .max_by_key(|&r| counts[usize::from(r)])
        .filter(|&r| counts[usize::from(r)] > 0)
        .unwrap_or(0)
}

/// Waits up to `timeout` for the screen of session `p` to show what `looks` takes; panics with
/// `what` (the last capture kept as the artifact `name`) else.
fn until_screen(
    p: &CsPolicy,
    what: &str,
    name: &str,
    timeout: Duration,
    looks: impl Fn(&RgbImage) -> bool,
) {
    if let Err(last) = screen::wait_until(&p.s.sway, timeout, looks) {
        p.s.artifacts.write(name, last.to_ppm());
        panic!("{what}: see {name} in {}", p.s.artifacts.dir().display());
    }
}

/// The revisions of effect 1 the CPU watch measured over the last two seconds in session
/// `p`, each as `kokectl effects status` names it (`effect 1 r2`) with its frames.
fn running(p: &CsPolicy) -> BTreeMap<String, u64> {
    Ipc::of(p.s.sway.runtime_dir(), &p.s.kokewm)
        .effects()
        .windows
        .into_iter()
        .filter(|w| w.pass == "cpu" && w.declaration.starts_with("effect 1 r"))
        .map(|w| (w.declaration, w.submissions))
        .collect()
}

/// Polls the watch of session `p` until `done` gives something of what it measured.
fn until<T>(
    p: &CsPolicy,
    what: &str,
    mut done: impl FnMut(&BTreeMap<String, u64>) -> Option<T>,
) -> T {
    let mut last = BTreeMap::new();
    let reached = poll(STEP, POLL, || {
        last = running(p);
        done(&last)
    });
    reached.unwrap_or_else(|| panic!("{what}: the watch measured {last:?}"))
}

#[test]
fn nested_hot_reload_effects() {
    let artifacts = Artifacts::new("nested_hot_reload_effects");
    let first = artifacts.path(FILE);
    fs::write(&first, source(&long())).expect("the policy's source");
    let setup = Source {
        files: &[(FILE, &first)],
        state: None,
        cache: None,
        animations: ANIMATED,
        args: &[],
    };
    let (mut p, _) = policy_source::start_logging(artifacts, &setup, LOG);
    p.reloaded("the source's trial", 1);
    let saved = p.s.artifacts.path("config/policy").join(FILE);
    let empty = screen::capture(&p.s.sway);

    p.c.map(WINDOW);
    let first_runs = Deadline::after(LONG_RUNS);
    let old = until(&p, "the first window opens on the policy's effect", |r| {
        (r.len() == 1).then(|| r.keys().next().cloned()).flatten()
    });
    until_screen(
        &p,
        "the first window is translucent while its opening runs",
        "first-opening.ppm",
        STEP,
        |s| translucent(s, &empty, 0),
    );
    let load_bound = |what: &str| {
        format!(
            "a load-bound run: {what}, {:?} after its map (the opening runs {LONG_RUNS:?})",
            LONG_RUNS.saturating_sub(first_runs.remaining())
        )
    };

    fs::write(&saved, source(SHORT)).expect("the save");
    let batches = p.reloaded("the saved duration's trial", 2);
    // The watch's windows are the frames of the last two seconds and stand still while
    // nothing is drawn: the screen tells whether the first opening still runs.
    let at_batch = screen::capture(&p.s.sway);
    if !translucent(&at_batch, &empty, 0) {
        p.s.artifacts.write("at-batch.ppm", at_batch.to_ppm());
        panic!(
            "{}",
            load_bound("the save's batch came after the first window's opening ended")
        );
    }
    let at_batch = level(&at_batch, &empty, 0);
    until_screen(
        &p,
        "the running opening goes on after the batch: its alpha still rises",
        "after-batch.ppm",
        STEP,
        |s| translucent(s, &empty, 0) && level(s, &empty, 0) > at_batch,
    );
    let after_batch = running(&p);
    assert!(
        after_batch.len() == 1 && after_batch.contains_key(&old),
        "the running opening goes on on its revision after the batch: {after_batch:?}"
    );

    p.c.map(WINDOW);
    until_screen(
        &p,
        "the next window is translucent while its opening (the saved revision's) runs",
        "next-opening.ppm",
        LOOK,
        |s| translucent(s, &empty, 1),
    );
    let new = until(&p, "the next window opens on a new revision", |r| {
        r.keys().find(|d| **d != old).cloned()
    });
    until(
        &p,
        "the next window's opening, of the saved duration, ends while the first one's runs",
        |r| {
            assert!(
                r.contains_key(&old) || !r.contains_key(&new),
                "{}: {r:?}",
                load_bound("the first window's opening ended before the next one's")
            );
            (!r.contains_key(&new) && r.contains_key(&old)).then_some(())
        },
    );
    until_screen(
        &p,
        "the next window is opaque at its opening's end, and the first one still translucent",
        "next-opened.ppm",
        STEP,
        |s| opaque(s, 1) && translucent(s, &empty, 0),
    );

    fs::write(&saved, "this is no C#").expect("a broken save");
    p.wait_for_status("the save that does not compile", |status| {
        status.contains("does not compile")
    });
    p.c.map(WINDOW);
    until(
        &p,
        "a window opened after the broken save runs the saved revision",
        |r| r.contains_key(&new).then_some(()),
    );
    let effects = Ipc::of(p.s.sway.runtime_dir(), &p.s.kokewm).effects();
    assert_eq!(effects.source, "declared", "the effects are kept");
    assert!(
        running(&p).keys().all(|d| *d == old || *d == new),
        "no other revision: {:?}",
        running(&p)
    );
    assert_eq!(
        p.count(|l| l.contains(RESET)),
        batches,
        "the broken save declares nothing"
    );
    assert_eq!(p.missed(), 0, "the host answered every request in time");
    p.s.close_from_host();
}
