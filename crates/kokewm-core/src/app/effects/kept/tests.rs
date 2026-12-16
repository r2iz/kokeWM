// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 of the outputs' kept blurs (judgment-log 134, J-10046-J-10051): a stale glass's wait
//! (due after K attempts of its output, expired after KEPT_FOR), the refresh generations, and
//! when the output is asked to draw again (and when not: a static desktop goes idle, J-10034).

use std::time::Duration;

use koke_time::MonoTime;
use smithay::backend::renderer::utils::CommitCounter;

use super::{KEPT_FOR, KeptGlasses, REFRESH_AFTER_FRAMES};
use crate::elements::ui::aero::{KeptReport, MadeGlass, Wait};
use crate::input::OutputId;

const OUT: OutputId = OutputId(1);
const OTHER: OutputId = OutputId(2);

fn at(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(ms))
}

/// A glass of the pieces `ids` (its key the first), drawn and admissible, at generation 0.
fn glass(ids: &[u64]) -> MadeGlass {
    MadeGlass {
        key: ids[0],
        ids: ids.to_vec(),
        drawn: true,
        admissible: true,
        generation: 0,
        refreshed: false,
        look: CommitCounter::default(),
    }
}

fn report(glasses: Vec<MadeGlass>) -> KeptReport {
    KeptReport { glasses }
}

/// The wait `kept` tells `OUT`'s frame at `now` of the glass of `ids`.
fn wait(kept: &KeptGlasses, ids: &[u64], now: MonoTime) -> Option<Wait> {
    kept.view(OUT, now).wait(ids.iter().copied())
}

/// A glass first seen stale after attempt n of its output (n = 1 here) waits the views of
/// attempts n + 1 to n + K and is due from the view of attempt n + K + 1 on (K = 3: the K
/// attempts after the one that marked it went by; J-10047 as judgment-log 145 amended it),
/// whatever other outputs did, and stays due while stale.
#[test]
fn a_glass_seen_stale_is_due_after_three_attempts_of_its_output() {
    assert_eq!(REFRESH_AFTER_FRAMES, 3);
    let mut kept = KeptGlasses::default();
    kept.made(OUT, report(vec![glass(&[7, 8])]));
    assert_eq!(wait(&kept, &[7, 8], at(0)), None, "not stale yet");
    kept.frame_done(OUT, [(8, 1)], at(0));
    let first = wait(&kept, &[7, 8], at(0)).expect("stale");
    assert_eq!(first.since, 1, "{first:?}");
    assert!(!first.due && first.eligible && !first.expired, "{first:?}");
    for n in 2..=REFRESH_AFTER_FRAMES {
        kept.frame_done(OUT, [(8, n)], at(0));
        kept.frame_done(OTHER, [], at(0));
        let w = wait(&kept, &[7, 8], at(0)).expect("stale");
        assert!(!w.due, "after {n} attempts: {w:?}");
        assert_eq!(w.since, 1, "the attempt it was first seen at stays");
    }
    kept.frame_done(OUT, [(8, 4)], at(0));
    let due = wait(&kept, &[7, 8], at(0)).expect("stale");
    assert!(due.due, "{due:?}");
    kept.frame_done(OUT, [(8, 5)], at(0));
    assert!(
        wait(&kept, &[7, 8], at(0)).is_some_and(|w| w.due),
        "stays due"
    );
}

/// A glass stale for KEPT_FOR (since its output first saw it stale) is expired, and stays so
/// until it is no longer stale (it blurred again); marked again, it waits anew.
#[test]
fn a_glass_stale_for_kept_for_is_expired_until_refreshed() {
    let ms = u64::try_from(KEPT_FOR.as_millis()).expect("a short time");
    assert_eq!(ms, 250);
    let mut kept = KeptGlasses::default();
    kept.made(OUT, report(vec![glass(&[5])]));
    kept.frame_done(OUT, [(5, 1)], at(1_000));
    assert!(
        !wait(&kept, &[5], at(1_000 + ms - 1))
            .expect("stale")
            .expired
    );
    assert!(wait(&kept, &[5], at(1_000 + ms)).expect("stale").expired);
    kept.frame_done(OUT, [(5, 3)], at(1_000 + ms + 50));
    assert!(
        wait(&kept, &[5], at(1_000 + ms + 60))
            .expect("stale")
            .expired,
        "still stale: still expired"
    );
    kept.frame_done(OUT, [], at(1_000 + ms + 70));
    assert_eq!(wait(&kept, &[5], at(1_000 + ms + 80)), None, "it blurred");
    kept.frame_done(OUT, [(5, 1)], at(2_000));
    assert!(
        !wait(&kept, &[5], at(2_000 + ms - 1))
            .expect("stale again")
            .expired,
        "it waits anew"
    );
}

/// The generation a frame gave a glass that blurred again is told to the next frames while
/// they make the glass (it stays in its commit, so its refresh asks one capture).
#[test]
fn a_refresh_bumps_the_generation_which_stays_while_the_glass_is_made() {
    let mut kept = KeptGlasses::default();
    kept.made(OUT, report(vec![glass(&[9, 10]), glass(&[20])]));
    assert_eq!(kept.view(OUT, at(0)).generation(9), 0);
    kept.frame_done(OUT, [(10, 1)], at(0));
    let refreshed = MadeGlass {
        generation: 1,
        refreshed: true,
        ..glass(&[9, 10])
    };
    kept.made(OUT, report(vec![refreshed.clone(), glass(&[20])]));
    kept.frame_done(OUT, [], at(7));
    let view = kept.view(OUT, at(7));
    assert_eq!(view.generation(9), 1, "{view:?}");
    assert_eq!(view.generation(20), 0);
    kept.made(
        OUT,
        report(vec![
            MadeGlass {
                refreshed: false,
                ..refreshed
            },
            glass(&[20]),
        ]),
    );
    kept.frame_done(OUT, [], at(14));
    assert_eq!(kept.view(OUT, at(14)).generation(9), 1, "stays");
    assert_eq!(kept.view(OTHER, at(14)).generation(9), 0, "its output's");
}

/// A glass a frame did not make loses its generation: it comes back as a new element.
#[test]
fn an_unmade_glass_loses_its_generation() {
    let mut kept = KeptGlasses::default();
    let refreshed = MadeGlass {
        generation: 3,
        refreshed: true,
        ..glass(&[9])
    };
    kept.made(OUT, report(vec![refreshed]));
    assert_eq!(kept.view(OUT, at(0)).generation(9), 3, "control");
    kept.made(OUT, report(vec![glass(&[20])]));
    assert_eq!(kept.view(OUT, at(0)).generation(9), 0);
}

/// While a glass the scene draws is stale, may go ahead and fits after the frontmost window's
/// glasses, the output is asked to draw again after each attempt, before its wait is over
/// too (so that the attempts pass on a static desktop: F7).
#[test]
fn a_redraw_is_asked_while_an_admissible_stale_glass_waits() {
    let mut kept = KeptGlasses::default();
    kept.made(OUT, report(vec![glass(&[1]), glass(&[2, 3])]));
    for n in 1..=REFRESH_AFTER_FRAMES + 1 {
        assert!(kept.frame_done(OUT, [(3, n)], at(n)), "attempt {n}");
    }
    assert!(!kept.frame_done(OTHER, [(3, 1)], at(9)), "another output's");
}

/// No redraw while no glass is stale.
#[test]
fn no_redraw_without_a_stale_glass() {
    let mut kept = KeptGlasses::default();
    kept.made(OUT, report(vec![glass(&[1]), glass(&[2, 3])]));
    assert!(
        kept.frame_done(OUT, [(2, 1)], at(0)),
        "control: a stale one"
    );
    assert!(!kept.frame_done(OUT, [], at(7)));
    assert!(
        !kept.frame_done(OUT, [(99, 1)], at(14)),
        "a stale piece of no glass the frame made"
    );
}

/// No redraw for a stale glass that cannot fit after the frontmost window's glasses (J-10034):
/// no frame can let it blur, so a static desktop goes idle.
#[test]
fn no_redraw_for_a_stale_glass_that_cannot_fit_after_the_front_window() {
    let mut kept = KeptGlasses::default();
    kept.made(OUT, report(vec![glass(&[1]), glass(&[2])]));
    assert!(kept.frame_done(OUT, [(2, 1)], at(0)), "control: it fits");
    let cannot = MadeGlass {
        admissible: false,
        ..glass(&[2])
    };
    kept.made(OUT, report(vec![glass(&[1]), cannot]));
    assert!(!kept.frame_done(OUT, [(2, 2)], at(7)));
}

/// No redraw for a stale glass past KEPT_FOR that cannot fit either: its tints show at the next
/// frame that comes for another reason (J-10050).
#[test]
fn no_redraw_for_a_stale_glass_past_kept_for_that_cannot_fit() {
    let mut kept = KeptGlasses::default();
    let cannot = MadeGlass {
        admissible: false,
        ..glass(&[2])
    };
    kept.made(OUT, report(vec![glass(&[2])]));
    assert!(kept.frame_done(OUT, [(2, 1)], at(0)), "control: it fits");
    let late = at(KEPT_FOR.as_millis() as u64 + 10);
    assert!(
        wait(&kept, &[2], late).expect("stale").expired,
        "past KEPT_FOR"
    );
    kept.made(OUT, report(vec![cannot]));
    assert!(!kept.frame_done(OUT, [(2, 1)], late));
}

/// No redraw for a stale glass of a window the scene does not draw (fx draws it mapped, its
/// glass left out: a refresh of it never takes; F9).
#[test]
fn no_redraw_for_an_undrawn_window_s_stale_glass() {
    let mut kept = KeptGlasses::default();
    kept.made(OUT, report(vec![glass(&[4])]));
    assert!(kept.frame_done(OUT, [(4, 1)], at(0)), "control: drawn");
    let undrawn = MadeGlass {
        drawn: false,
        ..glass(&[4])
    };
    kept.made(OUT, report(vec![undrawn]));
    assert!(!kept.frame_done(OUT, [(4, 2)], at(7)));
}

/// A glass that blurred again in a frame but is still stale with no new mark after it (its
/// refresh did not take: Smithay skipped it under an opaque window, or the frame failed) asks
/// no redraw and may not go ahead, until koke-render marks it again (J-10051).
#[test]
fn a_glass_whose_refresh_did_not_take_asks_no_redraw_until_it_is_marked_again() {
    let mut kept = KeptGlasses::default();
    kept.made(OUT, report(vec![glass(&[6, 7])]));
    assert!(kept.frame_done(OUT, [(6, 2), (7, 1)], at(0)));
    assert!(wait(&kept, &[6, 7], at(0)).expect("stale").eligible);
    let tried = MadeGlass {
        generation: 1,
        refreshed: true,
        ..glass(&[6, 7])
    };
    kept.made(OUT, report(vec![tried.clone()]));
    assert!(
        !kept.frame_done(OUT, [(6, 2), (7, 1)], at(7)),
        "no new mark: it did not take"
    );
    assert!(!wait(&kept, &[6, 7], at(7)).expect("stale").eligible);
    let made = MadeGlass {
        refreshed: false,
        ..tried
    };
    kept.made(OUT, report(vec![made.clone()]));
    assert!(!kept.frame_done(OUT, [(6, 2), (7, 1)], at(14)), "still");
    kept.made(OUT, report(vec![made]));
    assert!(
        kept.frame_done(OUT, [(6, 2), (7, 2)], at(21)),
        "marked again"
    );
    assert!(wait(&kept, &[6, 7], at(21)).expect("stale").eligible);
}

/// A stale glass whose own look changes (moved, resized, cut again, its filter animated: what
/// its pieces blur) waits again from the attempt it last changed at, as a glass first seen
/// stale does: while it changes every frame it is never due and never expired (its tints show
/// steadily, as before the kept blurs), and once it settles it is due K attempts later
/// (judgment-log 134, J-10097). Its marks and whether it may go ahead stay.
#[test]
fn a_stale_glass_that_changes_waits_again_from_its_change() {
    let mut kept = KeptGlasses::default();
    let looking = |look: usize| MadeGlass {
        look: CommitCounter::from(look),
        ..glass(&[3, 4])
    };
    kept.made(OUT, report(vec![looking(1)]));
    kept.frame_done(OUT, [(3, 1)], at(0));
    assert_eq!(wait(&kept, &[3, 4], at(0)).map(|w| w.since), Some(1));
    let mut ms = 0;
    for n in 2..=12u64 {
        ms += 40;
        kept.made(OUT, report(vec![looking(n as usize)]));
        kept.frame_done(OUT, [(3, n), (4, 1)], at(ms));
        let w = wait(&kept, &[3, 4], at(ms)).expect("stale");
        assert_eq!(w.since, n, "it changed at attempt {n}: {w:?}");
        assert!(!w.due && !w.expired && w.eligible, "attempt {n}: {w:?}");
    }
    // It settles: the same look from now on.
    for n in 13..13 + REFRESH_AFTER_FRAMES {
        ms += 7;
        kept.made(OUT, report(vec![looking(12)]));
        kept.frame_done(OUT, [(3, 12), (4, 1)], at(ms));
        let w = wait(&kept, &[3, 4], at(ms)).expect("stale");
        assert_eq!(w.since, 12, "attempt {n}: {w:?}");
        assert_eq!(w.due, n >= 12 + REFRESH_AFTER_FRAMES, "attempt {n}: {w:?}");
    }
    assert!(wait(&kept, &[3, 4], at(ms)).is_some_and(|w| w.due));
}

/// An output that goes is forgotten: its stale glasses, generations and attempts.
#[test]
fn an_output_that_goes_is_forgotten() {
    let mut kept = KeptGlasses::default();
    let refreshed = MadeGlass {
        generation: 2,
        refreshed: true,
        ..glass(&[1])
    };
    kept.made(OUT, report(vec![refreshed]));
    for n in 0..4 {
        kept.frame_done(OUT, [(1, 1)], at(n));
    }
    let view = kept.view(OUT, at(4));
    assert!(view.wait([1]).is_some_and(|w| w.due), "control: {view:?}");
    assert_eq!(view.generation(1), 2, "control");
    kept.output_gone(OUT);
    let view = kept.view(OUT, at(4));
    assert_eq!(view.wait([1]), None);
    assert_eq!(view.generation(1), 0);
    kept.frame_done(OUT, [(1, 1)], at(5));
    assert_eq!(
        kept.view(OUT, at(5)).wait([1]).map(|w| (w.since, w.due)),
        Some((1, false)),
        "its attempts start again"
    );
}
