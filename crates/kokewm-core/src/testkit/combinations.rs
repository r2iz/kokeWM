// SPDX-License-Identifier: GPL-3.0-or-later
//! The L2 combinations of M5a (m5a-plan F1, 6.2; m5a-tables 5.2): the thirteen axes of a TTY
//! head's frame (the output, a capture riding on it, the scanout candidate, the color, VRR,
//! the cursor's source, the transform, the candidate window's look, a framebuffer effect, the
//! lock, the candidate's source format, a plane that refuses, and the point a device loss is
//! injected at), the fixture's constraints between them, and the 32 combinations P01–P32 that
//! cover every pair of levels the constraints allow.
//!
//! The rows are the ones a deterministic greedy covering builds ([`pairwise`]: seeded with the
//! first pair not covered yet, each axis then given the first level that covers the most pairs
//! not covered yet and leaves the row completable), the rule of the wave-0 generator
//! (`target/m5a/wave0/ADR-logs/pairwise.py`). This module's tests check that the table is what
//! the rule builds and that it covers every allowed pair, so that a change of an axis or a
//! constraint rebuilds it by the same rule. The GPU rig of `app/tty/gpu_tests/combinations`
//! runs each row; H01–H08, the crossings no pair brings, are hand-written tests there.

/// One of the three heads of this desk (Fixture: DP-2 4K144 at 1.5, vrr_capable, its
/// monitor's HDR sink; DP-4 and HDMI-A-2 1080p60 at 1.0, not vrr_capable).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Head {
    Dp2,
    Dp4,
    HdmiA2,
}

/// A capture riding on the output's frames (`OutputFacts.capture`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Riding {
    None,
    /// The cursor as metadata, or hidden: frames without the cursor.
    NoCursor,
    /// The cursor painted into the frames.
    Embedded,
}

/// What is offered to a plane besides the cursor.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Offer {
    /// No dmabuf of a client.
    None,
    /// A fullscreen window's dmabuf of the output's size (the primary plane's candidate).
    Fullscreen,
    /// A video's subsurface over a fullscreen window (an overlay plane's candidate).
    Video,
}

/// The output's color: its encode and the depth of its scanout buffers.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Color {
    Sdr8,
    Sdr10,
    Hdr,
}

/// The head's VRR.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Vrr {
    /// The monitor cannot vary its refresh.
    Incapable,
    /// It can, and VRR is off.
    Off,
    /// VRR is applied, and a cursor moved alone waits for the content (throttled).
    Throttled,
}

/// Where the cursor's image comes from.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum CursorSource {
    /// The theme's image.
    Theme,
    /// A client's surface, one buffer pixel to one physical pixel.
    ClientUnscaled,
    /// A client's surface shown larger than its buffer.
    ClientScaled,
    /// No cursor shows.
    Hidden,
}

/// The output's transform.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Turn {
    Normal,
    Quarter,
}

/// How the candidate's window looks (M4's effects).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    /// As it is.
    Identity,
    /// Under an effect (a window opacity below whole).
    Effect,
}

/// The candidate's source format.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    Rgb8,
    /// Not 8-bit RGB: YUV or 10-bit RGB.
    Other,
}

/// A plane that refuses what it would take, once.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum PlaneFault {
    None,
    Primary,
    /// The cursor plane does not take the cursor (`NotTaken`).
    Cursor,
    /// Every overlay plane refuses.
    Overlays,
}

/// Where a device loss is injected (m5a-plan 4.9's six points of the IPC injection).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum LossPoint {
    /// Before a configuration of the head is prepared.
    BeforePrepare,
    /// Before the queue of the next frame.
    BeforeQueue,
    /// After a queue, its flip pending.
    AfterQueue,
    /// While a frame is on screen, before the next one replaces it.
    BeforeReplace,
    /// While the session is paused.
    Paused,
    /// While the head is powered off.
    PoweredOff,
}

/// One combination of the thirteen axes.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Combination {
    pub(crate) id: &'static str,
    pub(crate) head: Head,
    pub(crate) riding: Riding,
    pub(crate) offer: Offer,
    pub(crate) color: Color,
    pub(crate) vrr: Vrr,
    pub(crate) cursor: CursorSource,
    pub(crate) turn: Turn,
    pub(crate) look: Look,
    pub(crate) invert: bool,
    pub(crate) locked: bool,
    pub(crate) source: Source,
    pub(crate) fault: PlaneFault,
    pub(crate) loss: LossPoint,
}

/// How many levels each axis has, in the order of [`Combination::levels`].
const LEVELS: [u8; 13] = [3, 3, 3, 3, 3, 4, 2, 2, 2, 2, 2, 4, 6];

/// A row being built: each axis's level, if chosen.
type Partial = [Option<u8>; 13];

/// A pair of levels of two axes, the first axis the lower: (axis, level, axis, level).
type Pair = (usize, u8, usize, u8);

impl Combination {
    /// The level of each axis, in the order of [`LEVELS`].
    pub(crate) fn levels(&self) -> [u8; 13] {
        [
            self.head as u8,
            self.riding as u8,
            self.offer as u8,
            self.color as u8,
            self.vrr as u8,
            self.cursor as u8,
            self.turn as u8,
            self.look as u8,
            u8::from(self.invert),
            u8::from(self.locked),
            self.source as u8,
            self.fault as u8,
            self.loss as u8,
        ]
    }
}

/// The fixture's constraints (m5a-tables 5.2), over the axes chosen so far: HDR and VRR on
/// DP-2 only, and DP-2 never without VRR; without a candidate its source is 8-bit RGB; a
/// primary plane's fault needs the fullscreen candidate, the overlays' the video; the cursor
/// plane's needs a cursor.
fn allowed(row: &Partial) -> bool {
    let [
        head,
        _,
        offer,
        color,
        vrr,
        cursor,
        _,
        _,
        _,
        _,
        source,
        fault,
        _,
    ] = *row;
    let (dp2, hdr, incapable) = (Head::Dp2 as u8, Color::Hdr as u8, Vrr::Incapable as u8);
    let not_dp2 = head.is_some_and(|h| h != dp2);
    let no_offer = offer == Some(Offer::None as u8);
    !(color == Some(hdr) && not_dp2
        || vrr.is_some_and(|v| v != incapable) && not_dp2
        || head == Some(dp2) && vrr == Some(incapable)
        || no_offer && source.is_some_and(|s| s != Source::Rgb8 as u8)
        || fault == Some(PlaneFault::Primary as u8)
            && offer.is_some_and(|o| o != Offer::Fullscreen as u8)
        || fault == Some(PlaneFault::Overlays as u8)
            && offer.is_some_and(|o| o != Offer::Video as u8)
        || fault == Some(PlaneFault::Cursor as u8) && cursor == Some(CursorSource::Hidden as u8))
}

/// Whether the axes not chosen yet can be chosen within the constraints.
fn completable(row: &mut Partial, from: usize) -> bool {
    let Some(axis) = (from..row.len()).find(|&axis| row[axis].is_none()) else {
        return allowed(row);
    };
    for level in 0..LEVELS[axis] {
        row[axis] = Some(level);
        if allowed(row) && completable(row, axis + 1) {
            row[axis] = None;
            return true;
        }
    }
    row[axis] = None;
    false
}

/// Every pair of levels of two axes that some row within the constraints has.
fn allowed_pairs() -> Vec<Pair> {
    let mut pairs = Vec::new();
    for i in 0..LEVELS.len() {
        for j in i + 1..LEVELS.len() {
            for a in 0..LEVELS[i] {
                for b in 0..LEVELS[j] {
                    let mut row = [None; 13];
                    row[i] = Some(a);
                    row[j] = Some(b);
                    if allowed(&row) && completable(&mut row, 0) {
                        pairs.push((i, a, j, b));
                    }
                }
            }
        }
    }
    pairs
}

/// The pairs of levels of a row.
fn pairs_of(row: &[u8; 13]) -> impl Iterator<Item = Pair> + '_ {
    (0..row.len()).flat_map(move |i| (i + 1..row.len()).map(move |j| (i, row[i], j, row[j])))
}

/// The greedy covering of every allowed pair: each row is seeded with the first pair not
/// covered yet (by axis, then level), then each axis left gets the first level that covers
/// the most pairs not covered yet with the levels chosen so far and leaves the row
/// completable.
pub(crate) fn pairwise() -> Vec<[u8; 13]> {
    let mut todo: std::collections::BTreeSet<Pair> = allowed_pairs().into_iter().collect();
    let mut rows = Vec::new();
    while let Some(&(i, a, j, b)) = todo.first() {
        let mut row: Partial = [None; 13];
        row[i] = Some(a);
        row[j] = Some(b);
        for axis in 0..row.len() {
            if row[axis].is_some() {
                continue;
            }
            let mut best: Option<(u8, usize)> = None;
            for level in 0..LEVELS[axis] {
                row[axis] = Some(level);
                if !(allowed(&row) && completable(&mut row, 0)) {
                    continue;
                }
                let gain = (0..row.len())
                    .filter(|&other| other != axis)
                    .filter_map(|other| {
                        let level_there = row[other]?;
                        let pair = if other < axis {
                            (other, level_there, axis, level)
                        } else {
                            (axis, level, other, level_there)
                        };
                        todo.contains(&pair).then_some(())
                    })
                    .count();
                if best.is_none_or(|(_, most)| gain > most) {
                    best = Some((level, gain));
                }
            }
            row[axis] = best.map(|(level, _)| level);
        }
        let row = row.map(|level| level.expect("a completable row gets every level"));
        for pair in pairs_of(&row) {
            todo.remove(&pair);
        }
        rows.push(row);
    }
    rows
}

/// A row of [`PAIRWISE`].
#[expect(
    clippy::too_many_arguments,
    reason = "one argument per axis, in the table's order"
)]
const fn row(
    id: &'static str,
    head: Head,
    riding: Riding,
    offer: Offer,
    color: Color,
    vrr: Vrr,
    cursor: CursorSource,
    turn: Turn,
    look: Look,
    invert: bool,
    locked: bool,
    source: Source,
    fault: PlaneFault,
    loss: LossPoint,
) -> Combination {
    Combination {
        id,
        head,
        riding,
        offer,
        color,
        vrr,
        cursor,
        turn,
        look,
        invert,
        locked,
        source,
        fault,
        loss,
    }
}

use CursorSource::{ClientScaled, ClientUnscaled, Hidden, Theme};
use Head::{Dp2, Dp4, HdmiA2};
use LossPoint::{AfterQueue, BeforePrepare, BeforeQueue, BeforeReplace, Paused, PoweredOff};
use Offer::{Fullscreen, Video};
use Turn::{Normal, Quarter};

/// m5a-tables 5.2's P01–P32, in its columns' order: the output, the capture, the candidate,
/// the color, VRR, the cursor, the transform, the window's look, the framebuffer effect, the
/// lock, the source, the plane's fault and the loss point.
#[rustfmt::skip]
pub(crate) const PAIRWISE: [Combination; 32] = [
    row("P01", Dp2, Riding::None, Offer::None, Color::Sdr8, Vrr::Off, Theme, Normal, Look::Identity, false, false, Source::Rgb8, PlaneFault::None, BeforePrepare),
    row("P02", Dp2, Riding::NoCursor, Fullscreen, Color::Sdr10, Vrr::Throttled, ClientUnscaled, Quarter, Look::Effect, true, true, Source::Other, PlaneFault::Primary, BeforeQueue),
    row("P03", Dp2, Riding::Embedded, Video, Color::Hdr, Vrr::Off, ClientScaled, Quarter, Look::Identity, true, false, Source::Other, PlaneFault::Cursor, AfterQueue),
    row("P04", Dp2, Riding::None, Fullscreen, Color::Hdr, Vrr::Throttled, Hidden, Normal, Look::Effect, false, true, Source::Rgb8, PlaneFault::None, BeforeReplace),
    row("P05", Dp2, Riding::None, Video, Color::Sdr10, Vrr::Off, ClientUnscaled, Normal, Look::Identity, false, true, Source::Rgb8, PlaneFault::Overlays, Paused),
    row("P06", Dp2, Riding::None, Offer::None, Color::Sdr10, Vrr::Throttled, ClientScaled, Quarter, Look::Effect, false, false, Source::Rgb8, PlaneFault::Cursor, PoweredOff),
    row("P07", Dp4, Riding::None, Offer::None, Color::Sdr8, Vrr::Incapable, ClientUnscaled, Quarter, Look::Effect, true, true, Source::Rgb8, PlaneFault::None, AfterQueue),
    row("P08", Dp4, Riding::NoCursor, Video, Color::Sdr8, Vrr::Incapable, Hidden, Normal, Look::Identity, false, false, Source::Other, PlaneFault::Overlays, BeforeQueue),
    row("P09", Dp4, Riding::Embedded, Fullscreen, Color::Sdr8, Vrr::Incapable, Theme, Normal, Look::Effect, true, true, Source::Rgb8, PlaneFault::Primary, PoweredOff),
    row("P10", Dp4, Riding::Embedded, Offer::None, Color::Sdr10, Vrr::Incapable, Hidden, Quarter, Look::Identity, false, false, Source::Rgb8, PlaneFault::None, BeforeReplace),
    row("P11", Dp4, Riding::NoCursor, Offer::None, Color::Sdr8, Vrr::Incapable, ClientScaled, Normal, Look::Identity, false, true, Source::Rgb8, PlaneFault::Cursor, Paused),
    row("P12", Dp4, Riding::NoCursor, Fullscreen, Color::Sdr10, Vrr::Incapable, Theme, Quarter, Look::Identity, true, false, Source::Other, PlaneFault::Primary, BeforePrepare),
    row("P13", HdmiA2, Riding::None, Offer::None, Color::Sdr8, Vrr::Incapable, Theme, Normal, Look::Identity, false, false, Source::Rgb8, PlaneFault::Cursor, BeforeQueue),
    row("P14", HdmiA2, Riding::NoCursor, Fullscreen, Color::Sdr10, Vrr::Incapable, ClientScaled, Quarter, Look::Effect, true, true, Source::Other, PlaneFault::None, Paused),
    row("P15", HdmiA2, Riding::Embedded, Video, Color::Sdr8, Vrr::Incapable, ClientUnscaled, Normal, Look::Effect, false, false, Source::Rgb8, PlaneFault::Overlays, BeforePrepare),
    row("P16", HdmiA2, Riding::None, Offer::None, Color::Sdr8, Vrr::Incapable, Hidden, Normal, Look::Identity, true, false, Source::Rgb8, PlaneFault::None, PoweredOff),
    row("P17", HdmiA2, Riding::None, Fullscreen, Color::Sdr8, Vrr::Incapable, ClientScaled, Normal, Look::Identity, false, false, Source::Other, PlaneFault::Primary, AfterQueue),
    row("P18", HdmiA2, Riding::NoCursor, Video, Color::Sdr8, Vrr::Incapable, Theme, Normal, Look::Identity, true, false, Source::Other, PlaneFault::Overlays, BeforeReplace),
    row("P19", Dp2, Riding::NoCursor, Offer::None, Color::Hdr, Vrr::Off, Theme, Normal, Look::Effect, false, false, Source::Rgb8, PlaneFault::None, BeforeQueue),
    row("P20", Dp2, Riding::NoCursor, Offer::None, Color::Sdr10, Vrr::Throttled, Theme, Normal, Look::Identity, false, false, Source::Rgb8, PlaneFault::None, AfterQueue),
    row("P21", Dp2, Riding::NoCursor, Video, Color::Hdr, Vrr::Off, ClientUnscaled, Normal, Look::Identity, false, false, Source::Other, PlaneFault::Overlays, PoweredOff),
    row("P22", Dp2, Riding::Embedded, Video, Color::Sdr8, Vrr::Throttled, Theme, Normal, Look::Identity, false, false, Source::Rgb8, PlaneFault::None, Paused),
    row("P23", Dp2, Riding::Embedded, Offer::None, Color::Sdr8, Vrr::Off, ClientScaled, Normal, Look::Identity, false, false, Source::Rgb8, PlaneFault::None, BeforeQueue),
    row("P24", Dp2, Riding::None, Fullscreen, Color::Sdr8, Vrr::Off, Hidden, Normal, Look::Identity, false, false, Source::Rgb8, PlaneFault::Primary, BeforeReplace),
    row("P25", Dp2, Riding::None, Fullscreen, Color::Sdr8, Vrr::Off, ClientUnscaled, Normal, Look::Identity, false, false, Source::Rgb8, PlaneFault::Cursor, BeforeReplace),
    row("P26", Dp2, Riding::None, Fullscreen, Color::Hdr, Vrr::Off, Theme, Normal, Look::Identity, false, false, Source::Rgb8, PlaneFault::Primary, Paused),
    row("P27", Dp2, Riding::None, Offer::None, Color::Hdr, Vrr::Throttled, ClientScaled, Normal, Look::Identity, false, true, Source::Rgb8, PlaneFault::Cursor, BeforePrepare),
    row("P28", Dp2, Riding::None, Video, Color::Sdr8, Vrr::Throttled, ClientScaled, Quarter, Look::Identity, false, false, Source::Rgb8, PlaneFault::Overlays, AfterQueue),
    row("P29", Dp2, Riding::None, Offer::None, Color::Sdr8, Vrr::Off, ClientScaled, Normal, Look::Identity, false, false, Source::Rgb8, PlaneFault::None, BeforeReplace),
    row("P30", Dp2, Riding::None, Offer::None, Color::Sdr8, Vrr::Off, Hidden, Normal, Look::Identity, false, false, Source::Rgb8, PlaneFault::None, BeforePrepare),
    row("P31", Dp2, Riding::None, Offer::None, Color::Sdr8, Vrr::Off, Hidden, Normal, Look::Identity, false, false, Source::Rgb8, PlaneFault::None, AfterQueue),
    row("P32", Dp2, Riding::None, Offer::None, Color::Sdr8, Vrr::Off, Hidden, Normal, Look::Identity, false, false, Source::Rgb8, PlaneFault::None, Paused),
];

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{PAIRWISE, allowed, allowed_pairs, pairs_of, pairwise};

    /// m5a-tables 5.2: the table is what the greedy covering builds, row for row.
    #[test]
    fn the_table_is_what_the_pairwise_rule_builds() {
        let built = pairwise();
        let table: Vec<[u8; 13]> = PAIRWISE.iter().map(|c| c.levels()).collect();
        assert_eq!(table, built);
    }

    /// Every row keeps to the fixture's constraints, and the rows cover every pair of levels
    /// some row within them has (680).
    #[test]
    fn the_rows_cover_every_allowed_pair_within_the_constraints() {
        for c in &PAIRWISE {
            assert!(allowed(&c.levels().map(Some)), "{c:?}");
        }
        let covered: BTreeSet<_> = PAIRWISE
            .iter()
            .flat_map(|c| pairs_of(&c.levels()).collect::<Vec<_>>())
            .collect();
        let needed = allowed_pairs();
        assert_eq!(needed.len(), 680);
        let missing: Vec<_> = needed.iter().filter(|p| !covered.contains(p)).collect();
        assert!(missing.is_empty(), "not covered: {missing:?}");
    }

    #[test]
    fn the_rows_are_named_p01_to_p32_in_order() {
        let names: Vec<String> = (1..=32).map(|n| format!("P{n:02}")).collect();
        let ids: Vec<&str> = PAIRWISE.iter().map(|c| c.id).collect();
        assert_eq!(ids, names);
    }
}
