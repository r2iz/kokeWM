// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 of the glasses' log (judgment-log 131, 134): a window's glass past an output's blur area
//! is logged once while the window and the output stay, with its numbers, once as it draws the
//! blur it kept and once as it draws its tint alone, and its later frames are not (`kokectl
//! effects status` counts them); a glass that blurs again after its drop keeps S11's rule
//! (logged as it starts and when what it is changes).

use tracing::Level;

use super::GlassLog;
use crate::elements::ui::aero::{GlassArea, PastArea};
use crate::input::OutputId;
use crate::testkit::log_capture::capture;
use crate::wm::WindowId;

const PAST: &str = "a window's glass draws its tint alone: past the output's blur area";
const KEPT: &str =
    "a window's glass draws the blur it kept, refreshed in turn: past the output's blur area";
const GLASS: &str = "a window's glass blurs on an output";

fn window(i: u32) -> WindowId {
    WindowId::from_parts(i, 1)
}

/// A glass of window `i` past the area that draws its tint alone.
fn past(i: u32, read: u64, left: u64) -> PastArea {
    PastArea {
        window: window(i),
        read,
        left,
        kept: false,
    }
}

/// A glass of window `i` past the area that draws the blur it kept.
fn kept(i: u32, read: u64, left: u64) -> PastArea {
    PastArea {
        kept: true,
        ..past(i, read, left)
    }
}

/// Judgment-log 134 (J-10056): a window's glass past the area is logged once as it draws the
/// blur it kept and once as it draws its tint alone (past the time a kept blur is drawn),
/// each with its numbers, whichever comes first and however often they take turns.
#[test]
fn a_glass_past_the_area_is_logged_once_as_kept_and_once_as_tint() {
    let mut log = GlassLog::default();
    let ((), captured) = capture(|| {
        for _ in 0..3 {
            log.past_area(OutputId(1), &[kept(7, 9_000, 8_000)], 20_000);
        }
        log.past_area(OutputId(1), &[past(7, 9_000, 7_000)], 20_000);
        for _ in 0..2 {
            log.past_area(OutputId(1), &[kept(7, 9_000, 8_000)], 20_000);
            log.past_area(OutputId(1), &[past(7, 9_000, 7_000)], 20_000);
        }
    });
    let [kept_line] = captured.lines(KEPT)[..] else {
        panic!("one kept line: {captured:?}");
    };
    let [tint_line] = captured.lines(PAST)[..] else {
        panic!("one tint line: {captured:?}");
    };
    let shown = window(7).to_string();
    for (line, left) in [(kept_line, "8000"), (tint_line, "7000")] {
        assert_eq!(line.level, Level::INFO);
        let fields: Vec<(&str, &str)> = line.written_fields().collect();
        assert_eq!(
            fields,
            [
                ("window", shown.as_str()),
                ("output", "1"),
                ("read", "9000"),
                ("left", left),
                ("cap", "20000"),
            ],
            "{line:?}"
        );
    }
}

#[test]
fn a_glass_past_the_area_is_logged_once_with_its_numbers() {
    let mut log = GlassLog::default();
    let ((), captured) = capture(|| {
        for _ in 0..3 {
            log.past_area(OutputId(1), &[past(7, 9_000, 8_000)], 20_000);
        }
    });
    let [line] = captured.lines(PAST)[..] else {
        panic!("one line: {captured:?}");
    };
    assert_eq!(line.level, Level::INFO);
    let fields: Vec<(&str, &str)> = line.written_fields().collect();
    let shown = window(7).to_string();
    assert_eq!(
        fields,
        [
            ("window", shown.as_str()),
            ("output", "1"),
            ("read", "9000"),
            ("left", "8000"),
            ("cap", "20000"),
        ],
        "{line:?}"
    );
}

#[test]
fn each_window_on_each_output_is_logged_apart_and_again_once_forgotten() {
    let mut log = GlassLog::default();
    let count = |log: &mut GlassLog, output: u32, past: &[PastArea]| -> usize {
        let ((), captured) = capture(|| log.past_area(OutputId(output), past, 20_000));
        captured.lines(PAST).len()
    };
    assert_eq!(
        count(&mut log, 1, &[past(1, 9_000, 0), past(2, 9_000, 0)]),
        2
    );
    assert_eq!(
        count(&mut log, 2, &[past(1, 9_000, 0)]),
        1,
        "another output"
    );
    assert_eq!(
        count(&mut log, 1, &[past(1, 9_000, 0), past(2, 9_000, 0)]),
        0
    );
    log.follow_windows(&[window(2)]);
    assert_eq!(
        count(&mut log, 1, &[past(1, 9_000, 0), past(2, 9_000, 0)]),
        1,
        "the window that went and came back"
    );
    log.output_gone(OutputId(1));
    assert_eq!(
        count(&mut log, 1, &[past(2, 9_000, 0)]),
        1,
        "the output that went"
    );
}

/// The glass's own line keeps S11's rule across a drop: logged as it starts, not again when
/// it blurs again as it was.
#[test]
fn a_glass_that_blurs_again_after_its_drop_is_not_logged_again() {
    let mut log = GlassLog::default();
    let area = GlassArea {
        glass: 4_000,
        client: 3_000,
        covered: 0,
        under: 3_000,
    };
    let ((), captured) = capture(|| {
        log.frame(OutputId(1), &[(window(3), area)]);
        log.past_area(OutputId(1), &[past(3, 9_000, 1_000)], 20_000);
        log.frame(OutputId(1), &[(window(3), area)]);
        log.past_area(OutputId(1), &[past(3, 9_000, 1_000)], 20_000);
        log.frame(OutputId(1), &[(window(3), area)]);
    });
    assert_eq!(captured.lines(GLASS).len(), 1, "{captured:?}");
    assert_eq!(captured.lines(PAST).len(), 1, "{captured:?}");
}
