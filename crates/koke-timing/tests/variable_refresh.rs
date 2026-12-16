// SPDX-License-Identifier: GPL-3.0-or-later
//! `VblankClock` while VRR is applied (m5a-plan V4: 3 の 16 and 3 の 19; ADR-006's M5a
//! addendum, 8; ADR-028 decision 17; m5a-tables 4.5): its targets, and how long a cursor-only
//! update waits for the content.

use std::time::Duration;

use koke_time::MonoTime;
use koke_timing::ClockEvent::{self, *};
use koke_timing::{
    ClockActions, FlipLimits, FrameClock, Grid, PresentOutcome, VariableRefresh, VblankClock,
};
use proptest::prelude::*;

const QUEUED: ClockEvent = Presented(PresentOutcome::Queued);
const UNCHANGED: ClockEvent = Presented(PresentOutcome::Unchanged { ack: None });

/// The mode's refresh, which is also the shortest interval of the range (VRR's highest rate
/// is the mode's).
const REFRESH: Duration = Duration::from_millis(7);
const SHORTEST: Duration = REFRESH;
/// The longest interval of the range (48 Hz, rounded).
const LONGEST: Duration = Duration::from_millis(20);
const LIMITS: FlipLimits = FlipLimits {
    late: Duration::from_secs(1),
    lost: Duration::from_secs(12),
};

fn ms(n: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(n))
}

fn us(n: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_micros(n))
}

/// VRR applied, the cursor waiting up to the longest interval.
const THROTTLED: VariableRefresh = VariableRefresh {
    shortest: SHORTEST,
    cursor_wait: Some(LONGEST),
};

/// VRR applied, the cursor moving at once.
const FREE: VariableRefresh = VariableRefresh {
    shortest: SHORTEST,
    cursor_wait: None,
};

fn shown(at: MonoTime) -> ClockEvent {
    Shown { at, refresh: None }
}

/// A clock whose first frame was queued at 0 ms and seen at 100 ms (its flip done), idle,
/// with `vrr`.
fn idle_at_100(vrr: Option<VariableRefresh>) -> VblankClock {
    let mut c = VblankClock::new(REFRESH, LIMITS);
    c.set_variable(vrr);
    assert!(c.handle(Damage, ms(0)).render.is_some());
    c.handle(QUEUED, ms(0));
    c.handle(shown(ms(100)), ms(100));
    c.handle(FrameDone, ms(100));
    assert!(!c.has_work());
    c
}

fn target_of(d: &ClockActions) -> MonoTime {
    d.render.expect("a render")
}

/// m5a-plan V4's table (L0): under VRR a frame targets the shortest interval after the later
/// of now and the last frame seen, never the fixed grid of the vblanks: a commit before the
/// shortest interval since the last frame, a commit after a quiet longer than the range's
/// longest interval. While VRR is wanted but not applied (the clock is not told), and after
/// it is let go, the grid is fixed.
#[test]
fn the_table_of_the_targets_under_vrr() {
    struct Row {
        what: &'static str,
        vrr: Option<VariableRefresh>,
        damage_at: MonoTime,
        target: MonoTime,
    }
    let rows = [
        Row {
            what: "a commit before the shortest interval",
            vrr: Some(FREE),
            damage_at: ms(102),
            target: ms(109),
        },
        Row {
            what: "a commit after a quiet longer than the range",
            vrr: Some(FREE),
            damage_at: us(400_500),
            target: us(407_500),
        },
        Row {
            what: "wanted but not applied: the fixed grid",
            vrr: None,
            damage_at: us(400_500),
            target: ms(401),
        },
        Row {
            what: "the cursor's wait changes nothing of the targets",
            vrr: Some(THROTTLED),
            damage_at: ms(102),
            target: ms(109),
        },
    ];
    for row in rows {
        let mut c = idle_at_100(row.vrr);
        let d = c.handle(Damage, row.damage_at);
        assert_eq!(target_of(&d), row.target, "{}", row.what);
        assert_eq!(c.next_target(row.damage_at), row.target, "{}", row.what);
    }
}

/// The grid the clock paces with is what the app's plan and presentation read (ADR-028
/// decision 13): variable with the shortest interval while VRR is applied, fixed with the
/// mode's refresh otherwise, both from the last frame seen.
#[test]
fn the_grid_follows_the_vrr_applied() {
    let mut c = idle_at_100(None);
    assert_eq!(
        c.grid(),
        Grid::Fixed {
            shown: Some(ms(100)),
            refresh: REFRESH
        }
    );
    c.set_variable(Some(THROTTLED));
    assert_eq!(
        c.grid(),
        Grid::Variable {
            shown: Some(ms(100)),
            shortest: SHORTEST
        }
    );
    c.set_variable(None);
    let d = c.handle(Damage, ms(130));
    assert_eq!(target_of(&d), ms(135), "the grid of the last vblank seen");
}

/// A switch between the grids never takes a target back (ADR-006 decision 2).
#[test]
fn a_switch_of_the_grid_never_takes_a_target_back() {
    let mut c = idle_at_100(Some(FREE));
    let d = c.handle(Damage, ms(106));
    assert_eq!(target_of(&d), ms(113));
    c.handle(UNCHANGED, ms(106));
    c.set_variable(None);
    let d = c.handle(Damage, ms(106));
    assert_eq!(target_of(&d), ms(113), "not the fixed grid's 107");
}

/// m5a-tables 4.5: a throttled output's cursor-only update waits for the content's next
/// frame or the wait after the last frame seen, whichever comes first; then the frame that
/// shows it lowers the hold (Smithay's SKIP_CURSOR_ONLY_UPDATES).
#[test]
fn a_cursor_move_waits_until_the_wait_after_the_last_frame() {
    let mut c = idle_at_100(Some(THROTTLED));

    let d = c.handle(CursorMoved, ms(101));
    assert_eq!(d.render, None);
    assert_eq!(d.timer, Some(ms(120)));
    assert!(c.holds_cursor());
    assert!(c.has_work());
    assert_eq!(c.handle(CursorMoved, ms(110)).timer, Some(ms(120)));

    let d = c.handle(Timer, ms(120));
    assert_eq!(target_of(&d), ms(127));
    assert!(!c.holds_cursor(), "the frame of the cursor shows it");
    c.handle(QUEUED, ms(120));
    assert!(!c.has_work());
}

/// The content's frame takes the cursor along: once it is queued nothing waits.
#[test]
fn a_content_frame_takes_the_cursor_along() {
    let mut c = idle_at_100(Some(THROTTLED));
    c.handle(CursorMoved, ms(101));

    let d = c.handle(Damage, ms(105));
    assert_eq!(target_of(&d), ms(112));
    assert!(
        c.holds_cursor(),
        "a frame that changes only the cursor is skipped"
    );
    let d = c.handle(QUEUED, ms(105));
    assert!(!c.holds_cursor());
    assert!(d.timer.is_none_or(|t| t > ms(120)), "{d:?}");
    c.handle(shown(ms(112)), ms(112));
    let d = c.handle(FrameDone, ms(112));
    assert_eq!(d.render, None);
    assert!(!c.has_work());
}

/// A frame skipped because only the cursor changed (unchanged) leaves the cursor waiting.
#[test]
fn a_skipped_frame_leaves_the_cursor_waiting() {
    let mut c = idle_at_100(Some(THROTTLED));
    c.handle(CursorMoved, ms(101));
    c.handle(Damage, ms(105));

    let d = c.handle(UNCHANGED, ms(105));
    assert_eq!(d.timer, Some(ms(120)));
    assert!(c.holds_cursor());
    let d = c.handle(Timer, ms(120));
    assert_eq!(target_of(&d), ms(127));
    assert!(!c.holds_cursor());
}

/// A move while a flip is pending waits from that flip's frame, once seen.
#[test]
fn a_move_during_a_flip_waits_from_that_flip() {
    let mut c = idle_at_100(Some(THROTTLED));
    c.handle(Damage, ms(105));
    c.handle(QUEUED, ms(105));
    let d = c.handle(CursorMoved, ms(106));
    assert_eq!(d.render, None);

    c.handle(shown(ms(112)), ms(112));
    let d = c.handle(FrameDone, ms(112));
    assert_eq!(d.render, None);
    assert_eq!(d.timer, Some(ms(132)));
}

/// A move long after the last frame (beyond the wait) shows at once.
#[test]
fn a_move_after_a_long_quiet_shows_at_once() {
    let mut c = idle_at_100(Some(THROTTLED));
    let d = c.handle(CursorMoved, ms(300));
    assert_eq!(target_of(&d), ms(307));
    assert!(!c.holds_cursor());
}

/// Without a wait (no VRR applied, the content still: m5a-tables 4.5's first and last rows)
/// the cursor moves at once.
#[test]
fn without_a_wait_the_cursor_moves_at_once() {
    for vrr in [None, Some(FREE)] {
        let mut c = idle_at_100(vrr);
        let d = c.handle(CursorMoved, ms(101));
        assert!(d.render.is_some(), "{vrr:?}");
        assert!(!c.holds_cursor());
    }
}

/// The wait ending (the content stopped, VRR let go) shows a waiting cursor at the next
/// decision, which the clock asks for.
#[test]
fn a_cursor_waiting_when_the_wait_ends_shows_at_once() {
    let mut c = idle_at_100(Some(THROTTLED));
    c.handle(CursorMoved, ms(101));

    assert!(c.set_variable(Some(FREE)), "a decision is due");
    assert!(!c.holds_cursor());
    let d = c.handle(Poll, ms(102));
    assert_eq!(target_of(&d), ms(109));
    assert!(!c.set_variable(Some(FREE)), "nothing changed");
}

/// A pause forgets the waiting cursor: the resume redraws in full.
#[test]
fn a_pause_forgets_the_waiting_cursor() {
    let mut c = idle_at_100(Some(THROTTLED));
    c.handle(CursorMoved, ms(101));
    let d = c.handle(Pause, ms(102));
    assert_eq!(d.timer, None);
    assert!(!c.holds_cursor());
    let d = c.handle(
        Resume {
            flip_pending: false,
        },
        ms(200),
    );
    assert!(d.render.is_some());
}

/// m5a-plan 2.1 の 7 (the flips' count and the longest wait): ten seconds of a cursor moving
/// every millisecond over still content, on a display that flips a queued frame at once but
/// no sooner than the shortest interval after the flip before. At most the range's lowest
/// rate times ten plus one flips, and each move shows within the wait (and the frame's
/// shortest interval) of when it was made.
#[test]
fn ten_seconds_of_a_cursor_over_still_content_flip_at_the_lowest_rate() {
    let mut desk = Desk::new(idle_at_100(Some(THROTTLED)), ms(100));
    let end = ms(10_100);
    while desk.now < end {
        desk.step();
    }

    let lowest_hz = 1000 / u64::try_from(LONGEST.as_millis()).expect("ms");
    assert!(desk.flips <= lowest_hz * 10 + 1, "{} flips", desk.flips);
    assert!(
        desk.flips + 1 >= lowest_hz * 10,
        "{} flips: the cursor shows",
        desk.flips
    );
    assert!(
        desk.longest <= LONGEST + SHORTEST,
        "a move waited {:?}",
        desk.longest
    );
}

/// A clock over still content whose cursor moves every millisecond, and a display that flips
/// a queued frame no sooner than the shortest interval after the flip before.
struct Desk {
    clock: VblankClock,
    now: MonoTime,
    last_flip: MonoTime,
    timer: Option<MonoTime>,
    /// When the queued frame flips.
    flip_at: Option<MonoTime>,
    /// The oldest move no frame queued yet, and the oldest the queued frame shows.
    unshown: Option<MonoTime>,
    in_flight: Option<MonoTime>,
    flips: u64,
    /// The longest a move waited for the flip that showed it.
    longest: Duration,
}

impl Desk {
    fn new(clock: VblankClock, now: MonoTime) -> Self {
        Self {
            clock,
            now,
            last_flip: now,
            timer: None,
            flip_at: None,
            unshown: None,
            in_flight: None,
            flips: 0,
            longest: Duration::ZERO,
        }
    }

    /// The next event: the flip, the clock's timer or the next move.
    fn step(&mut self) {
        let next_move = after(self.now, Duration::from_millis(1));
        let next = [Some(next_move), self.timer, self.flip_at]
            .into_iter()
            .flatten()
            .min()
            .expect("a move");
        self.now = next;
        let d = if self.flip_at == Some(next) {
            self.flip_at = None;
            self.flips += 1;
            self.last_flip = next;
            if let Some(made) = self.in_flight.take() {
                self.longest = self.longest.max(next.saturating_duration_since(made));
            }
            self.clock.handle(shown(next), next);
            self.clock.handle(FrameDone, next)
        } else if self.timer == Some(next) {
            self.clock.handle(Timer, next)
        } else {
            self.unshown.get_or_insert(next);
            self.clock.handle(CursorMoved, next)
        };
        self.follow(d);
    }

    fn follow(&mut self, d: ClockActions) {
        self.timer = d.timer;
        if d.render.is_some() {
            let d = self.clock.handle(QUEUED, self.now);
            self.timer = d.timer;
            self.flip_at = Some(self.now.max(after(self.last_flip, SHORTEST)));
            self.in_flight = self.unshown.take();
        }
    }
}

fn after(t: MonoTime, d: Duration) -> MonoTime {
    t.checked_add(d).expect("in time")
}

/// The app at its simplest: obeys every decision, the display flips a queued frame after the
/// shortest interval since the flip before.
#[derive(Debug, Clone)]
enum Op {
    Damage,
    Cursor,
    Advance(u64),
    Vblank,
    Unchanged,
    Vrr(Option<VariableRefresh>),
}

fn op() -> impl Strategy<Value = Op> {
    let vrr = prop_oneof![
        Just(None),
        Just(Some(FREE)),
        Just(Some(THROTTLED)),
        (1u64..30, prop::option::of(1u64..60)).prop_map(|(shortest, wait)| Some(VariableRefresh {
            shortest: Duration::from_millis(shortest),
            cursor_wait: wait.map(Duration::from_millis),
        })),
    ];
    prop_oneof![
        3 => Just(Op::Damage),
        4 => Just(Op::Cursor),
        4 => (1u64..60).prop_map(Op::Advance),
        3 => Just(Op::Vblank),
        1 => Just(Op::Unchanged),
        1 => vrr.prop_map(Op::Vrr),
    ]
}

struct World {
    clock: VblankClock,
    vrr: Option<VariableRefresh>,
    now: MonoTime,
    timer: Option<MonoTime>,
    shown: Option<MonoTime>,
    target: Option<MonoTime>,
    flip: bool,
    damage: bool,
    cursor: bool,
    unchanged_next: bool,
}

impl World {
    fn new() -> Self {
        Self {
            clock: VblankClock::new(REFRESH, LIMITS),
            vrr: None,
            now: ms(1),
            timer: None,
            shown: None,
            target: None,
            flip: false,
            damage: true,
            cursor: false,
            unchanged_next: false,
        }
    }

    fn apply(&mut self, op: &Op) -> Result<(), TestCaseError> {
        match *op {
            Op::Damage => {
                self.damage = true;
                let d = self.clock.handle(Damage, self.now);
                self.act(d)?;
            }
            Op::Cursor => {
                self.cursor = true;
                let d = self.clock.handle(CursorMoved, self.now);
                self.act(d)?;
            }
            Op::Advance(by) => {
                let until = after(self.now, Duration::from_millis(by));
                while let Some(t) = self.timer.filter(|&t| t <= until) {
                    self.now = self.now.max(t);
                    self.timer = None;
                    let d = self.clock.handle(Timer, self.now);
                    self.act(d)?;
                }
                self.now = until;
            }
            Op::Vblank => {
                if self.flip {
                    self.flip = false;
                    self.shown = Some(self.now);
                    let d = self.clock.handle(shown(self.now), self.now);
                    prop_assert!(d.render.is_none());
                    self.timer = d.timer;
                    let d = self.clock.handle(FrameDone, self.now);
                    self.act(d)?;
                }
            }
            Op::Unchanged => self.unchanged_next = true,
            Op::Vrr(vrr) => {
                self.vrr = vrr;
                if self.clock.set_variable(vrr) {
                    let d = self.clock.handle(Poll, self.now);
                    self.act(d)?;
                }
            }
        }
        Ok(())
    }

    fn act(&mut self, d: ClockActions) -> Result<(), TestCaseError> {
        prop_assert!(d.timer.is_none_or(|t| t > self.now), "a due timer: {d:?}");
        self.timer = d.timer;
        let Some(target) = d.render else {
            if !self.damage && !self.cursor && !self.flip {
                prop_assert!(d.timer.is_none(), "an idle clock asks for {d:?}");
            }
            return Ok(());
        };
        prop_assert!(!self.flip, "renders while a flip is pending");
        prop_assert!(self.damage || self.cursor, "renders nothing");
        self.check_target(target)?;
        let outcome = if std::mem::take(&mut self.unchanged_next) {
            PresentOutcome::Unchanged { ack: None }
        } else {
            self.flip = true;
            self.cursor = false;
            PresentOutcome::Queued
        };
        self.damage = false;
        if !self.clock.holds_cursor() && !self.flip {
            // A frame that could show the cursor and changed nothing: it is shown.
            self.cursor = false;
        }
        let d = self.clock.handle(Presented(outcome), self.now);
        self.act(d)
    }

    /// ADR-006 decision 2: after now, never back, and at most the pacing's interval (the
    /// refresh, or under VRR the shortest interval, within the longest) after the later of
    /// now and the last frame seen, or the last target.
    fn check_target(&mut self, target: MonoTime) -> Result<(), TestCaseError> {
        prop_assert!(target > self.now, "targets {target:?} at {:?}", self.now);
        if let Some(last) = self.target {
            prop_assert!(target >= last, "targets {target:?} after {last:?}");
        }
        let interval = self.vrr.map_or(REFRESH, |v| v.shortest);
        let ahead = after(
            self.now.max(self.shown.unwrap_or(MonoTime::ORIGIN)),
            interval,
        );
        prop_assert!(
            target <= ahead.max(self.target.unwrap_or(MonoTime::ORIGIN)),
            "targets {target:?} at {:?}, the last seen {:?}, {:?}",
            self.now,
            self.shown,
            self.vrr
        );
        self.target = Some(target);
        Ok(())
    }

    /// Flips and lets time pass until nothing is left: every move was shown.
    fn settle(&mut self) -> Result<(), TestCaseError> {
        self.unchanged_next = false;
        for _ in 0..10 {
            self.apply(&Op::Vblank)?;
            self.apply(&Op::Advance(100))?;
        }
        prop_assert!(!self.damage, "damage never rendered");
        prop_assert!(!self.cursor, "a move never shown");
        prop_assert!(self.timer.is_none(), "a timer is left when idle");
        Ok(())
    }
}

proptest! {
    #[test]
    fn vrr_pacing_invariants_hold(ops in prop::collection::vec(op(), 1..80)) {
        let mut world = World::new();
        world.apply(&Op::Damage)?;
        for op in &ops {
            world.apply(op)?;
        }
        world.settle()?;
    }
}
