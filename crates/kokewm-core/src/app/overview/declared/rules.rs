// SPDX-License-Identifier: GPL-3.0-or-later
//! The input rules of a declared mode (m7-stage4-freeze 1.4; J-5556): kokeWM's fixed forms,
//! which a declaration only picks. Each is today's Rust mode's where one has it (the tests
//! hold them to it).
//!
//! | Rule | Today's |
//! |---|---|
//! | paging snap: a page is `period / COUNT` wide; the first axis's `x` goes to `k · width`, `k = round(x / width)`; CHOICE is `(origin + (reversed ? −k : k)) mod COUNT`, the origin the item chosen at the open (a group row's is item 0, the group shown; J-6818) | the cube's `prism.nearest(spin)` and `(shown + face) mod n` |
//! | the snap's motion: a timed one from where it is let go (still), a spring from the release's velocity | the cube's 350 ms WF circle (m7-plan 12.10: J-6106) |
//! | the page back: a refusal or a cancel takes the first axis to the nearest page of the item chosen at the open, by the snap's motion from where it is | the cube's `spin_to` and `cube_back` (O4) |
//! | hover: the nearest `for_each` node under the pointer in the last drawn frame chooses its item; none keeps CHOICE | expo's `expo_pointer_moved` |
//! | a click under the pointer on a GROUP node: the point mapped back to the output, the topmost shown window of that group on that output holding it, else the group | expo's `expo_clicked` |
//! | wheel: `v120 / 120` notches when the frame carries v120, else `value / 15` logical px; a part of a notch steps a part; clamped to `min..=max`; a step that is not finite is dropped | the cube's wheel (`NOTCH_PX`) |
//! | drag: a logical px of the pointer moves an axis by its scale; a clamped axis is clamped as it moves, a rubber one gives past its ends | the cube's spin and tilt |

use koke_geom::{Homography, OutputPhysical, Rect};
use koke_time::MonoTime;
use koke_ui::animate::{Precision, Transition};
use koke_ui::{Animation, Stage};

use super::super::cube::NOTCH_PX;
use super::mode::{ItemId, SnapTo, View};
use super::scene::{Frame, Hit};

/// Where a release snaps the drag's first axis, and the item it chooses (paging only).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Snapped {
    pub(crate) to: f64,
    pub(crate) choice: Option<usize>,
}

/// Where `x` snaps by `rule` with `count` items (the module's table), paging from item 0.
#[cfg(test)]
pub(crate) fn snap(x: f64, rule: SnapTo, count: usize) -> Snapped {
    snap_from(x, rule, count, 0)
}

/// Where `x` snaps by `rule` with `count` items, paging from item `origin` (the one chosen at
/// the open: page k chooses `(origin ± k) mod COUNT`; J-6818). A value that is not finite,
/// paging over no item, or a snap whose target is not finite (a step too fine for `x`) stays
/// and chooses nothing.
pub(crate) fn snap_from(x: f64, rule: SnapTo, count: usize, origin: usize) -> Snapped {
    let stays = Snapped {
        to: x,
        choice: None,
    };
    if !x.is_finite() {
        return stays;
    }
    let snapped = match rule {
        SnapTo::Nowhere => stays,
        SnapTo::Multiple(m) => Snapped {
            to: (x / m).round() * m,
            choice: None,
        },
        SnapTo::Pages(paging) if count > 0 => {
            let n = count as f64;
            let width = paging.period / n;
            let k = (x / width).round();
            let page = if paging.reversed { -k } else { k };
            let from = (origin % count) as f64;
            Snapped {
                to: k * width,
                choice: Some((from + page).rem_euclid(n) as usize % count),
            }
        }
        SnapTo::Pages(_) => stays,
    };
    if snapped.to.is_finite() {
        snapped
    } else {
        stays
    }
}

/// The page nearest `x` whose item is `item` by `rule` with `count` items paging from item
/// `origin` (a refusal's and a cancel's way back to the item chosen at the open: today's
/// cube's `spin_to`); none without paging, items or a finite value.
pub(crate) fn page_of(
    item: usize,
    x: f64,
    rule: SnapTo,
    count: usize,
    origin: usize,
) -> Option<f64> {
    let SnapTo::Pages(paging) = rule else {
        return None;
    };
    if count == 0 || !x.is_finite() {
        return None;
    }
    let n = count as f64;
    let width = paging.period / n;
    let nearest = (x / width).round();
    // Page k shows item (origin ± k) mod n: the pages of `item` are k ≡ ±(item − origin).
    let offset = item as f64 - (origin % count) as f64;
    let wanted = if paging.reversed { -offset } else { offset };
    let ahead = (wanted - nearest).rem_euclid(n);
    let pages = if ahead == 0.0 {
        vec![nearest]
    } else {
        vec![nearest + ahead - n, nearest + ahead]
    };
    pages
        .into_iter()
        .map(|k| k * width)
        .min_by(|a, b| (a - x).abs().total_cmp(&(b - x).abs()))
        .filter(|to| to.is_finite())
}

/// The snap's motion from `from` to `to` from `t`: a timed one starts still (along its curve
/// from where it was let go), a spring at the release's `velocity` (per second).
pub(crate) fn snap_motion(
    animation: &Animation,
    from: f64,
    velocity: f64,
    to: f64,
    t: MonoTime,
    precision: Precision,
) -> Transition<f64> {
    let velocity = match animation {
        Animation::Spring(_) if velocity.is_finite() => velocity,
        _ => 0.0,
    };
    Transition::new(animation, from, velocity, to, t, precision)
}

/// The item a hover at output point `p` chooses in `frame` (the last drawn): the nearest
/// `for_each` node's (its index in that frame and its ID); none keeps the choice.
pub(crate) fn hover(
    frame: &Frame,
    p: koke_geom::Point<f64, OutputPhysical>,
) -> Option<(usize, ItemId)> {
    frame
        .hit_where(p, |node| node.item.is_some())
        .and_then(|hit| hit.item)
}

/// What a click under the pointer shows.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Shows<W> {
    /// A window under the point (show_window).
    Window(W),
    /// The node's item itself: its group on a GROUP node (show_group), its window on the
    /// others (show_window).
    Item,
}

/// A window in the group's physical space before the group is projected.
pub(crate) struct GroupWindow<W> {
    pub(crate) id: W,
    pub(crate) rect: Rect<f64, OutputPhysical>,
    pub(crate) projection: Option<Homography<OutputPhysical, OutputPhysical>>,
}

/// Pick front to back, undoing each window's own turn after the group's map.
pub(crate) fn under_pointer<W>(
    hit: &Hit,
    windows: impl IntoIterator<Item = GroupWindow<W>>,
) -> Shows<W> {
    if hit.view != View::Group {
        return Shows::Item;
    }
    windows
        .into_iter()
        .find_map(|window| {
            let at = match window.projection {
                Some(map) => map.inverse()?.map(hit.at).ok()?,
                None => hit.at,
            };
            window
                .rect
                .contains_point(at)
                .then_some(Shows::Window(window.id))
        })
        .unwrap_or(Shows::Item)
}

/// The notches of a wheel's axis frame: `v120 / 120` when it carries v120 (not 0), else its
/// `value` over a notch's logical px.
pub(crate) fn notches(v120: i32, value: f64) -> f64 {
    if v120 != 0 {
        f64::from(v120) / 120.0
    } else {
        value / NOTCH_PX
    }
}

/// `value` stepped `notches` times by `step`, within `min..=max`; `value` if that is not
/// finite.
pub(crate) fn wheel(value: f64, notches: f64, step: f64, min: f64, max: f64) -> f64 {
    let next = value + notches * step;
    if next.is_nan() {
        return value;
    }
    let next = next.max(min).min(max);
    if next.is_finite() { next } else { value }
}

/// One axis of a drag: where the pointer has moved it, within its edge.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct DragAxis {
    raw: f64,
    edge: Option<Stage>,
}

impl DragAxis {
    /// An axis at `value` with `edge`.
    pub(crate) fn new(value: f64, edge: Option<Stage>) -> Self {
        Self { raw: value, edge }
    }

    /// The pointer moved `px` logical px along it, at `scale` a px: a clamped axis is clamped
    /// as it moves (a move back starts from the end), a rubber one keeps the whole move and
    /// gives past its ends.
    pub(crate) fn moved(&mut self, px: f64, scale: f64) {
        let next = self.raw + px * scale;
        if !next.is_finite() {
            return;
        }
        self.raw = match self.edge {
            Some(Stage::Rubber { .. }) | None => next,
            Some(stage) => stage.apply(next),
        };
    }

    /// Its value.
    pub(crate) fn value(&self) -> f64 {
        match self.edge {
            Some(stage @ Stage::Rubber { .. }) => stage.apply(self.raw),
            _ => self.raw,
        }
    }
}
