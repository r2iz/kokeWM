// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: the table of events and states (m5a-tables 3.2) and its invariants over any sequence.
//! L2 (`l2`): the holds of real client buffers in m5a-plan 4.5's scenarios that the holds'
//! side can write with fake flips and events.

use std::rc::Rc;

use koke_resource::census::Census;
use proptest::prelude::*;

use super::{HoldState, ScanoutHolds, ScanoutPlane, ScanoutRetirement, Settled};
use crate::app::census_keys::SCANOUT_HOLDS;
use crate::output::FrameId;

/// A held copy whose drop the tests see: its strong count falls when a hold lets it go.
type Held = Rc<&'static str>;
type Holds = ScanoutHolds<Held>;

fn f(id: u64) -> FrameId {
    FrameId(id)
}

/// The columns of the table: the state of the hold under test before the event.
#[derive(Copy, Clone, Debug)]
enum Column {
    Preparing,
    Queued2,
    OnScreen1,
    Unknown1,
}

const COLUMNS: [Column; 4] = [
    Column::Preparing,
    Column::Queued2,
    Column::OnScreen1,
    Column::Unknown1,
];

/// Holds with one hold, `copy` on the primary plane, in `column`'s state.
fn holds_in(column: Column, copy: &Held, census: &Census) -> Holds {
    let mut holds = Holds::new(census);
    holds.drawn(vec![(ScanoutPlane::Primary, copy.clone())]);
    match column {
        Column::Preparing => {}
        Column::Queued2 => holds.queued(f(2)),
        Column::OnScreen1 => {
            holds.queued(f(1));
            holds.flipped(f(1));
        }
        Column::Unknown1 => {
            holds.queued(f(1));
            holds.flipped(f(1));
            holds.flip_abandoned();
        }
    }
    holds
}

/// What a cell of the table expects of the hold under test.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Cell {
    /// The event does not happen in this state (m5a-tables' `—`; `DrmPresenter` refuses it,
    /// F2).
    Never,
    /// The hold keeps its state and its copy.
    Same,
    /// The hold moves to this state and keeps its copy.
    Becomes(HoldState),
    /// The hold retires on this evidence and drops its copy.
    Retired(ScanoutRetirement),
    /// The hold is dropped as unsent and drops its copy.
    Unsent,
}

/// A frame drawn and queued whose primary plane takes another buffer (the event's own).
fn next_frame_on_the_plane(holds: &mut Holds, id: FrameId) {
    holds.drawn(vec![(ScanoutPlane::Primary, Rc::new("next"))]);
    holds.queued(id);
}

/// The flip of frame 2, queued now if no frame is awaited.
fn flip_of_2_on_the_plane(holds: &mut Holds) -> Settled {
    if holds.awaited.is_none() {
        next_frame_on_the_plane(holds, f(2));
    }
    holds.flipped(f(2))
}

/// The flip of frame 2, queued now without the plane (composited) if no frame is awaited.
fn flip_of_2_without_the_plane(holds: &mut Holds) -> Settled {
    if holds.awaited.is_none() {
        holds.queued(f(2));
    }
    holds.flipped(f(2))
}

type Event = fn(&mut Holds) -> Settled;

/// m5a-tables 3.2, row by row. The rows of events that leave every hold as it is, with no
/// call (H-E12 the pause, H-E15 a rebuild, H-E16 `LostUnproven`, H-E19 a surface destroyed),
/// and H-E18 (`Stop::Fatal` drops the holds with the device) are L2 tests and
/// `dropping_the_holds_drops_every_copy`.
fn rows() -> Vec<(&'static str, Event, [Cell; 4])> {
    use Cell::{Becomes, Never, Retired, Same, Unsent};
    use HoldState::{OnScreen, Queued, Unknown};
    use ScanoutRetirement::{Disabled, ReplacedBy};
    vec![
        (
            "H-E1 drawn",
            |h| h.drawn(vec![(ScanoutPlane::Primary, Rc::new("new"))]),
            [Unsent, Never, Same, Same],
        ),
        (
            "H-E2 queued",
            |h| {
                h.queued(f(2));
                Settled::default()
            },
            [Becomes(Queued(f(2))), Never, Same, Same],
        ),
        (
            "H-E3 not queued",
            Holds::not_queued,
            [Unsent, Never, Same, Same],
        ),
        (
            "H-E4 flip on the same plane",
            flip_of_2_on_the_plane,
            [
                Never,
                Becomes(OnScreen(f(2))),
                Retired(ReplacedBy(f(2))),
                Retired(ReplacedBy(f(2))),
            ],
        ),
        (
            "H-E5 flip without the plane",
            flip_of_2_without_the_plane,
            [
                Never,
                Never,
                Retired(ReplacedBy(f(2))),
                Retired(ReplacedBy(f(2))),
            ],
        ),
        (
            "H-E6 a late flip event",
            |h| h.flipped(f(1)),
            [Same, Same, Same, Same],
        ),
        (
            "H-E7 flip abandoned",
            |h| {
                h.flip_abandoned();
                Settled::default()
            },
            [Never, Becomes(Unknown(f(2))), Becomes(Unknown(f(1))), Same],
        ),
        (
            "H-E8, H-E9 turned off",
            Holds::disabled,
            [Unsent, Never, Retired(Disabled), Retired(Disabled)],
        ),
        (
            "H-E10 turn-off refused",
            Holds::disable_unproven,
            [Unsent, Becomes(Unknown(f(2))), Same, Same],
        ),
        (
            "H-E11 refused, then set anew",
            |h| {
                h.disable_unproven();
                h.disabled()
            },
            [Never, Never, Retired(Disabled), Retired(Disabled)],
        ),
        (
            "H-E13 the resume's first flip",
            |h| {
                next_frame_on_the_plane(h, f(3));
                h.flipped(f(3))
            },
            [
                Never,
                Retired(ReplacedBy(f(3))),
                Retired(ReplacedBy(f(3))),
                Retired(ReplacedBy(f(3))),
            ],
        ),
        (
            "H-E14 a color switch's commit (no evidence; a frame drawn is not queued)",
            Holds::not_queued,
            [Unsent, Never, Same, Same],
        ),
        (
            "H-E17 a clean end",
            Holds::disabled,
            [
                Unsent,
                Retired(Disabled),
                Retired(Disabled),
                Retired(Disabled),
            ],
        ),
    ]
}

/// The state of the hold of `copy`, if one holds it.
fn state_of(holds: &Holds, copy: &Held) -> Option<HoldState> {
    holds
        .holds()
        .find(|(_, _, held)| Rc::ptr_eq(held, copy))
        .map(|(_, state, _)| state)
}

#[test]
fn every_cell_of_the_table_of_events_and_states() {
    for (row, event, cells) in rows() {
        for (column, expected) in COLUMNS.into_iter().zip(cells) {
            if expected == Cell::Never {
                continue;
            }
            let census = Census::default();
            let copy: Held = Rc::new("held");
            let mut holds = holds_in(column, &copy, &census);
            let before = state_of(&holds, &copy).expect("held");
            let settled = event(&mut holds);
            let after = state_of(&holds, &copy);
            let at = format!("{row} from {column:?}: {settled:?}");
            match expected {
                Cell::Never => unreachable!(),
                Cell::Same => assert_eq!(after, Some(before), "{at}"),
                Cell::Becomes(state) => assert_eq!(after, Some(state), "{at}"),
                Cell::Retired(evidence) => {
                    assert_eq!(after, None, "{at}");
                    assert_eq!(settled.evidence, Some(evidence), "{at}");
                    assert!(settled.retired >= 1, "{at}");
                }
                Cell::Unsent => {
                    assert_eq!(after, None, "{at}");
                    assert!(settled.unsent >= 1, "{at}");
                }
            }
            let kept = after.is_some();
            assert_eq!(Rc::strong_count(&copy), 1 + usize::from(kept), "{at}");
            assert_eq!(
                census.snapshot().count(SCANOUT_HOLDS),
                holds.holds().count() as u64,
                "{at}"
            );
        }
    }
}

/// H-E4's note: the buffer of the next frame too keeps its copy when the hold of the earlier
/// frame retires, so a buffer scanned out frame after frame stays held.
#[test]
fn the_same_buffer_frame_after_frame_stays_held() {
    let census = Census::default();
    let copy: Held = Rc::new("fullscreen");
    let mut holds = Holds::new(&census);
    for id in 1..=3 {
        holds.drawn(vec![(ScanoutPlane::Primary, copy.clone())]);
        holds.queued(f(id));
        let settled = holds.flipped(f(id));
        assert_eq!(settled.retired, usize::from(id > 1));
        assert_eq!(
            holds.holds().map(|(_, s, _)| s).collect::<Vec<_>>(),
            [HoldState::OnScreen(f(id))]
        );
        assert_eq!(Rc::strong_count(&copy), 2, "held at frame {id}");
    }
}

/// A flip retires the overlays' holds of earlier frames as well as the primary's, whether
/// or not its frame uses the overlay planes (H-E4 and H-E5 for each plane).
#[test]
fn a_flip_retires_every_plane_of_earlier_frames() {
    let census = Census::default();
    let (primary, overlay) = (Rc::new("primary"), Rc::new("video"));
    let mut holds = Holds::new(&census);
    holds.drawn(vec![
        (ScanoutPlane::Primary, primary.clone()),
        (ScanoutPlane::Overlay, overlay.clone()),
    ]);
    holds.queued(f(1));
    holds.flipped(f(1));
    assert_eq!(census.snapshot().count(SCANOUT_HOLDS), 2);

    holds.drawn(vec![(ScanoutPlane::Primary, primary.clone())]);
    holds.queued(f(2));
    let settled = holds.flipped(f(2));

    assert_eq!(
        settled,
        Settled {
            retired: 2,
            evidence: Some(ScanoutRetirement::ReplacedBy(f(2))),
            unsent: 0,
        }
    );
    assert_eq!(
        Rc::strong_count(&overlay),
        1,
        "the overlay's buffer is let go"
    );
    assert_eq!(
        holds.holds().map(|(p, s, _)| (p, s)).collect::<Vec<_>>(),
        [(ScanoutPlane::Primary, HoldState::OnScreen(f(2)))]
    );
}

/// An abandoned flip's late event changes nothing; the next flip retires what was
/// [`Unknown`](HoldState::Unknown) (m5a-plan 4.5's scenario 4 on the holds alone).
#[test]
fn unknown_holds_wait_for_the_next_flip() {
    let census = Census::default();
    let (a, b) = (Rc::new("a"), Rc::new("b"));
    let mut holds = Holds::new(&census);
    holds.drawn(vec![(ScanoutPlane::Primary, a.clone())]);
    holds.queued(f(1));
    holds.flipped(f(1));
    holds.drawn(vec![(ScanoutPlane::Primary, b.clone())]);
    holds.queued(f(2));
    holds.flip_abandoned();
    assert_eq!(
        holds.holds().map(|(_, s, _)| s).collect::<Vec<_>>(),
        [HoldState::Unknown(f(1)), HoldState::Unknown(f(2))]
    );

    assert_eq!(holds.flipped(f(2)), Settled::default(), "the late event");
    assert_eq!(census.snapshot().count(SCANOUT_HOLDS), 2);

    holds.queued(f(3));
    let settled = holds.flipped(f(3));
    assert_eq!(settled.retired, 2);
    assert_eq!(settled.evidence, Some(ScanoutRetirement::ReplacedBy(f(3))));
    assert!(holds.is_empty());
    assert_eq!((Rc::strong_count(&a), Rc::strong_count(&b)), (1, 1));
}

/// H-E18: `Stop::Fatal` drops the holds with the device; the census comes back.
#[test]
fn dropping_the_holds_drops_every_copy() {
    let census = Census::default();
    let copy: Held = Rc::new("held");
    let holds = holds_in(Column::Queued2, &copy, &census);
    drop(holds);
    assert_eq!(Rc::strong_count(&copy), 1);
    assert_eq!(census.snapshot().count(SCANOUT_HOLDS), 0);
}

/// An operation of a presenter on one output, as the property test drives it.
#[derive(Clone, Debug)]
enum Op {
    /// A draw whose planes take this many buffers (0: composited).
    Draw(usize),
    Queue,
    NotQueued,
    /// The flip awaited.
    Flip,
    /// The event of an earlier frame's flip.
    LateFlip(u64),
    Abandon,
    Disable,
    DisableUnproven,
}

fn any_op() -> impl Strategy<Value = Op> {
    prop_oneof![
        (0..3usize).prop_map(Op::Draw),
        Just(Op::Queue),
        Just(Op::NotQueued),
        Just(Op::Flip),
        (0..8u64).prop_map(Op::LateFlip),
        Just(Op::Abandon),
        Just(Op::Disable),
        Just(Op::DisableUnproven),
    ]
}

proptest! {
    /// Over any sequence a presenter can make (one flip awaited at a time, frames numbered
    /// up): a copy is let go only by a call that reports it, on the evidence of that call
    /// (a flip of the frame awaited, a turn-off); after the flip of a frame, no hold of an
    /// earlier frame is left; after a turn-off, nothing is held; the census follows.
    #[test]
    fn copies_go_only_on_evidence(ops in proptest::collection::vec(any_op(), 0..64)) {
        let census = Census::default();
        let mut holds = Holds::new(&census);
        let mut copies: Vec<Held> = Vec::new();
        let mut last = 0u64;
        let mut awaited: Option<u64> = None;
        let mut drawn = false;
        for op in ops {
            let alive = |copies: &[Held]| copies.iter().filter(|c| Rc::strong_count(c) > 1).count();
            let before = alive(&copies);
            let settled = match op {
                Op::Draw(n) if awaited.is_none() => {
                    let new: Vec<Held> = (0..n).map(|_| Rc::new("buffer")).collect();
                    copies.extend(new.iter().cloned());
                    let planes = new
                        .into_iter()
                        .enumerate()
                        .map(|(i, c)| {
                            let plane = if i == 0 { ScanoutPlane::Primary } else { ScanoutPlane::Overlay };
                            (plane, c)
                        })
                        .collect();
                    drawn = true;
                    let settled = holds.drawn(planes);
                    prop_assert_eq!(settled.retired, 0);
                    prop_assert_eq!(settled.evidence, None);
                    Some((settled, before + n))
                }
                Op::Queue if awaited.is_none() && drawn => {
                    last += 1;
                    holds.queued(f(last));
                    awaited = Some(last);
                    drawn = false;
                    None
                }
                Op::NotQueued => {
                    drawn = false;
                    let settled = holds.not_queued();
                    prop_assert_eq!(settled.retired, 0);
                    Some((settled, before))
                }
                Op::Flip => match awaited.take() {
                    Some(id) => {
                        let settled = holds.flipped(f(id));
                        if settled.retired > 0 {
                            prop_assert_eq!(settled.evidence, Some(ScanoutRetirement::ReplacedBy(f(id))));
                        }
                        prop_assert_eq!(settled.unsent, 0);
                        for (_, state, _) in holds.holds() {
                            prop_assert!(
                                state == HoldState::OnScreen(f(id)),
                                "{:?} after the flip of {}", state, id
                            );
                        }
                        Some((settled, before))
                    }
                    None => None,
                },
                Op::LateFlip(back) => {
                    let id = last.saturating_sub(back);
                    if awaited == Some(id) {
                        None
                    } else {
                        let settled = holds.flipped(f(id));
                        prop_assert_eq!(settled, Settled::default());
                        Some((settled, before))
                    }
                }
                Op::Abandon if awaited.is_some() => {
                    awaited = None;
                    holds.flip_abandoned();
                    Some((Settled::default(), before))
                }
                Op::Disable => {
                    awaited = None;
                    drawn = false;
                    let settled = holds.disabled();
                    if settled.retired > 0 {
                        prop_assert_eq!(settled.evidence, Some(ScanoutRetirement::Disabled));
                    }
                    prop_assert!(holds.is_empty());
                    Some((settled, before))
                }
                Op::DisableUnproven => {
                    awaited = None;
                    drawn = false;
                    let settled = holds.disable_unproven();
                    prop_assert_eq!(settled.retired, 0);
                    Some((settled, before))
                }
                _ => None,
            };
            if let Some((settled, expected_before)) = settled {
                let after = alive(&copies);
                prop_assert_eq!(
                    expected_before - after,
                    settled.retired + settled.unsent,
                    "copies let go = holds reported"
                );
            }
            prop_assert_eq!(census.snapshot().count(SCANOUT_HOLDS), holds.holds().count() as u64);
        }
    }
}

#[cfg(feature = "testkit")]
mod l2;
