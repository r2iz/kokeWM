// SPDX-License-Identifier: GPL-3.0-or-later
//! The virtual outputs (ADR-051): outputs with no monitor, which windows are put on to be
//! shared. This is what is wanted of them and where they lie; the runtime's virtual heads
//! (`app::runtime::virtual_heads`) make, change and take away the outputs to match, once an
//! iteration, the same under every backend.
//!
//! - Each is a desk of its own (`wm::Desk`): it shows only what was put on it, wherever the
//!   windows of the monitors reach. It lies apart from them for the clients and policies that
//!   know only coordinates ([`apart`]), and is no part of the desktop they make: a device's
//!   motion never enters it, and leaves it by its left edge (`State::desk_for`).
//! - The monitors do not move for one, and nothing goes to one by itself: the windows, the
//!   panels and the primary output choose among the monitors (`Outputs::monitors`).
//! - When one goes, its windows go to the nearest monitor, and none goes to a later one by
//!   itself. No later one has its name, its serial or its id.

#[cfg(all(test, feature = "testkit"))]
mod belonging_tests;
#[cfg(all(test, feature = "testkit"))]
mod desk_tests;
#[cfg(all(test, feature = "testkit"))]
mod dialog_tests;
#[cfg(all(test, feature = "testkit"))]
mod hand_tests;
#[cfg(all(test, feature = "testkit"))]
mod random_tests;

use std::collections::BTreeMap;

use koke_geom::{Framebuffer, GlobalLogical, OutputFrame, Point, Rect, Scale120, Size, Transform};
use rustix::rand::{GetRandomFlags, getrandom};
use smithay::output::{Output, PhysicalProperties, Subpixel};

use super::State;
use super::outputs::OutputEntry;
use crate::input::OutputId;
use crate::input::binding::Crossing;
use crate::output::configure::Mode;

/// How many run at once.
pub(crate) const MOST: usize = 4;
/// The least and the most pixels one has each way: the most bounds the memory of its scene
/// (128 MiB) and buffers.
pub(crate) const SIDE: (u32, u32) = (320, 4096);
/// The least and the most frames a second one shows.
pub(crate) const FPS: (u32, u32) = (30, 60);
/// How much farther than a window as wide as the widest monitor reaches one lies: what is drawn
/// around a window (its shadow, a menu at its edge).
const AROUND: i32 = 512;
/// The widest window that is counted with at least.
const WIDE: i32 = 4096;
/// `VIRTUAL-n`, each number once: what names one names no other after it.
const NAME_PREFIX: &str = "VIRTUAL-";

/// Names a virtual output from when it is wanted; never reused.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct VirtualId(u32);

impl VirtualId {
    /// Its number, for the backend's ids of it.
    pub(crate) fn get(self) -> u32 {
        self.0
    }
}

/// Why a virtual output is not wanted so.
#[derive(Copy, Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum VirtualOutputError {
    #[error("{MOST} virtual outputs run already")]
    TooMany,
    #[error("a virtual output has {} to {} pixels each way", SIDE.0, SIDE.1)]
    Size,
}

/// A virtual output that is wanted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Wanted {
    /// Its name.
    pub(crate) name: String,
    /// What no other has, of this session of kokeWM or another: a program that was allowed to
    /// show this one, and asks for it again by its serial, gets none for it.
    serial: String,
    pub(crate) mode: Mode,
}

impl Wanted {
    /// Its Smithay output, in no mode yet: no monitor's, so without a size, and known by its
    /// make and model (`HeadIdentity::is_virtual`).
    pub(crate) fn output(&self) -> Output {
        Output::new(
            self.name.clone(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "kokeWM".into(),
                model: "Virtual".into(),
                serial_number: self.serial.clone(),
            },
        )
    }
}

/// The virtual outputs that are wanted, the first wanted first.
#[derive(Debug)]
pub(crate) struct VirtualOutputs {
    wanted: BTreeMap<VirtualId, Wanted>,
    /// The number the next one gets.
    next: u32,
    /// Tells this session of kokeWM from the others in the serials.
    session: u64,
}

impl VirtualOutputs {
    /// None wanted yet.
    pub(crate) fn new() -> Self {
        let mut random = [0; 8];
        if let Err(e) = getrandom(&mut random, GetRandomFlags::empty()) {
            tracing::warn!(%e, "no randomness: the virtual outputs of two sessions look the same");
        }
        Self {
            wanted: BTreeMap::new(),
            next: 0,
            session: u64::from_ne_bytes(random),
        }
    }

    /// The virtual outputs wanted now.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (VirtualId, &Wanted)> {
        self.wanted.iter().map(|(of, wanted)| (*of, wanted))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.wanted.is_empty()
    }

    /// One more is wanted, in `mode`.
    fn want(&mut self, mode: Mode) -> Result<VirtualId, VirtualOutputError> {
        if self.wanted.len() >= MOST {
            return Err(VirtualOutputError::TooMany);
        }
        let of = VirtualId(self.next);
        self.next += 1;
        let wanted = Wanted {
            name: format!("{NAME_PREFIX}{}", self.next),
            serial: format!("{:016x}-{}", self.session, self.next),
            mode,
        };
        self.wanted.insert(of, wanted);
        Ok(of)
    }
}

/// The mode of a virtual output of `width` x `height` pixels that shows about `fps` frames a
/// second ([`FPS`] at the least and the most).
pub(crate) fn mode(width: u32, height: u32, fps: u32) -> Result<Mode, VirtualOutputError> {
    let (least, most) = SIDE;
    let side = |v: u32| {
        (least..=most)
            .contains(&v)
            .then_some(v.cast_signed())
            .ok_or(VirtualOutputError::Size)
    };
    let size = Size::new(side(width)?, side(height)?).map_err(|_| VirtualOutputError::Size)?;
    Ok(Mode {
        size,
        refresh_mhz: fps.clamp(FPS.0, FPS.1) * 1000,
    })
}

/// Where a virtual output as wide as `width` lies: where it is (`now`) while that is apart from
/// every one of `monitors`; else right of them and of `others` (the other virtual outputs), at
/// the monitors' top.
pub(crate) fn apart(
    width: i32,
    now: Option<Point<i32, GlobalLogical>>,
    monitors: &[Rect<i32, GlobalLogical>],
    others: &[Rect<i32, GlobalLogical>],
) -> Point<i32, GlobalLogical> {
    let widest = monitors.iter().map(|m| m.width()).max().unwrap_or(0);
    let gap = widest.max(width).max(WIDE) + AROUND;
    let right = |of: &[Rect<i32, GlobalLogical>]| of.iter().map(Rect::right).max();
    let monitors_end = right(monitors);
    if let Some(now) = now
        && monitors_end.is_none_or(|end| now.x() >= end.saturating_add(gap))
    {
        return now;
    }
    let end = monitors_end.max(right(others)).unwrap_or(0);
    let top = monitors.iter().map(Rect::top).min().unwrap_or(0);
    Point::new(end.saturating_add(gap), top)
}

impl State {
    /// The virtual outputs that are wanted.
    pub(crate) fn virtual_outputs(&self) -> &VirtualOutputs {
        &self.virtual_outputs
    }

    /// One more virtual output is wanted, in `mode`: it comes at the end of this iteration of
    /// the loop.
    pub(crate) fn want_virtual_output(
        &mut self,
        mode: Mode,
    ) -> Result<VirtualId, VirtualOutputError> {
        self.virtual_outputs.want(mode)
    }

    /// The virtual output `of` is to show `mode`.
    pub(crate) fn change_virtual_output(&mut self, of: VirtualId, mode: Mode) {
        if let Some(wanted) = self.virtual_outputs.wanted.get_mut(&of) {
            wanted.mode = mode;
        }
    }

    /// The virtual output `of` is wanted no more.
    pub(crate) fn drop_virtual_output(&mut self, of: VirtualId) {
        self.virtual_outputs.wanted.remove(&of);
    }

    /// The virtual output `of` cannot be made or shown (`why`): it is wanted no more, and the
    /// cast that asked for it ends.
    pub(crate) fn virtual_output_failed(&mut self, of: VirtualId, why: &str) {
        self.drop_virtual_output(of);
        self.end_cast_of_virtual(of, why);
    }

    /// A binding takes the window with the focus, or the pointer, over to the first virtual
    /// output, or back from one to the first monitor; why it could not is only logged.
    pub(super) fn cross_on_a_binding(&mut self, crossing: Crossing) {
        let window = self.windows.focus();
        let on = match crossing {
            Crossing::Window => window.and_then(|window| self.going_output(window)),
            Crossing::Pointer => self.pointer_output(),
        };
        let Some((there, to)) = on.and_then(|on| self.across(on)) else {
            tracing::info!(?crossing, "nothing to take over, or no virtual output");
            return;
        };
        match (crossing, window) {
            (Crossing::Window, Some(window)) => {
                let name = to.identity.connector.clone();
                if let Err(e) = self.send_window(window, None, Some(&name)) {
                    tracing::info!(to = name, "the window stays where it is: {e}");
                }
            }
            (Crossing::Window, None) => {}
            (Crossing::Pointer, _) => {
                let area = to.frame.logical_rect().to_f64();
                let (x, y) = (area.width() / 2.0, area.height() / 2.0);
                let middle = Point::new(area.left() + x, area.top() + y);
                self.take_cursor((middle, self.outputs.desk_of(there)));
            }
        }
    }

    /// The monitor the pointer is on; a virtual output, which nobody sees here, is none.
    pub(super) fn pointer_monitor(&self) -> Option<OutputId> {
        self.pointer_output().filter(|on| self.is_monitor(*on))
    }

    /// The monitor an overview opens on: the output under the pointer, else the focused
    /// window's, but in place of a virtual one, where its pictures of every window would be
    /// shown to others, the focused window's monitor, else the first.
    pub(super) fn overview_monitor(&self) -> Option<OutputId> {
        let focused = || (self.windows.focus()).and_then(|id| self.windows.output_of(id));
        let on = self.pointer_output().or_else(focused)?;
        [Some(on), focused()]
            .into_iter()
            .flatten()
            .find(|on| self.is_monitor(*on))
            .or_else(|| self.outputs.monitors().next().map(|(id, _)| id))
    }

    /// Whether output `id` is one the user looks at.
    pub(super) fn is_monitor(&self, id: OutputId) -> bool {
        self.outputs.get(id).is_some_and(|entry| !entry.is_virtual)
    }

    /// The output across from `on`: the first virtual one from a monitor, the first monitor
    /// from a virtual one.
    fn across(&self, on: OutputId) -> Option<(OutputId, &OutputEntry)> {
        let from_virtual = self.outputs.get(on)?.is_virtual;
        let mut outputs = self.outputs.iter();
        outputs.find(|(_, entry)| entry.is_virtual != from_virtual)
    }

    /// The frame of the virtual output of `mode_size`, which is output `id` of the table if it is
    /// there: apart from the outputs there are, and from the windows that wait for a monitor.
    pub(crate) fn virtual_frame(
        &self,
        mode_size: Size<i32, Framebuffer>,
        id: Option<OutputId>,
    ) -> Option<OutputFrame> {
        let frame = |at| OutputFrame::new(at, mode_size, Scale120::ONE, Transform::Normal).ok();
        let monitors: Vec<_> = (self.outputs.monitors())
            .map(|(_, entry)| entry.frame.logical_rect())
            .chain(self.outputs.place())
            .collect();
        let others: Vec<_> = (self.outputs.iter())
            .filter(|(other, entry)| entry.is_virtual && Some(*other) != id)
            .map(|(_, entry)| entry.frame.logical_rect())
            .collect();
        let now = id.and_then(|id| Some(self.outputs.get(id)?.frame.origin()));
        let width = frame(Point::new(0, 0))?.logical_rect().width();
        frame(apart(width, now, &monitors, &others))
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{GlobalLogical, Point, Rect};

    use super::{FPS, MOST, SIDE, VirtualOutputError, VirtualOutputs, apart, mode};

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect<i32, GlobalLogical> {
        Rect::from_edges(x, y, x + w, y + h).expect("a rect")
    }

    #[test]
    fn neither_a_name_nor_an_id_is_used_again() {
        let mut outputs = VirtualOutputs::new();
        let hd = mode(1280, 720, 60).expect("a mode");
        let ids: Vec<_> = (0..MOST).map(|_| outputs.want(hd).expect("room")).collect();
        assert_eq!(outputs.want(hd), Err(VirtualOutputError::TooMany));
        outputs.wanted.remove(&ids[1]);

        let again = outputs.want(hd).expect("room again");

        assert!(!ids.contains(&again));
        assert_eq!(outputs.wanted[&again].name, format!("VIRTUAL-{}", MOST + 1));
        let serials = |of: &VirtualOutputs| -> Vec<_> {
            of.iter()
                .map(|(_, wanted)| wanted.output().physical_properties().serial_number)
                .collect()
        };
        let mut other = VirtualOutputs::new();
        other.want(hd).expect("room");
        let mut all = [serials(&outputs), serials(&other)].concat();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), MOST + 1, "{all:?}");
        assert_eq!(outputs.iter().last().map(|(of, _)| of), Some(again));
    }

    #[test]
    fn a_mode_is_bounded() {
        let taken = mode(1920, 1080, 24).expect("a mode");
        assert_eq!((taken.size.w(), taken.size.h()), (1920, 1080));
        assert_eq!(taken.refresh_mhz, FPS.0 * 1000);
        assert_eq!(mode(1920, 1080, 240).expect("a mode").refresh_mhz, 60_000);
        for (w, h) in [
            (SIDE.0 - 1, 1080),
            (1920, SIDE.1 + 1),
            (0, 0),
            (u32::MAX, 1),
        ] {
            assert_eq!(mode(w, h, 60), Err(VirtualOutputError::Size), "{w}x{h}");
        }
    }

    /// No window as wide as a monitor reaches it from there, nor one on it a monitor.
    #[test]
    fn a_virtual_output_lies_apart_from_the_others() {
        let monitors = [rect(0, 200, 2560, 1440), rect(2560, 0, 5120, 1440)];
        let first = apart(1920, None, &monitors, &[]);
        assert_eq!(first, Point::new(7680 + 5120 + 512, 0));

        let there = rect(first.x(), first.y(), 1920, 1080);
        let second = apart(1920, None, &monitors, &[there]);
        assert_eq!(second, Point::new(there.right() + 5120 + 512, 0));
        assert_eq!(apart(800, None, &[], &[]), Point::new(4096 + 512, 0));
    }

    /// It stays where it is while it is apart, whatever the other virtual outputs do, and moves
    /// once a monitor comes near.
    #[test]
    fn a_virtual_output_moves_only_for_a_monitor_that_comes_near() {
        let now = Point::new(9000, 0);
        let far = [rect(0, 0, 1920, 1080)];
        assert_eq!(
            apart(1920, Some(now), &far, &[rect(6000, 0, 100, 100)]),
            now
        );
        assert_eq!(apart(1920, Some(now), &[], &[]), now, "no monitor is left");
        let near = [rect(0, 0, 4400, 1080)];
        assert_eq!(
            apart(1920, Some(now), &near, &[]),
            Point::new(4400 + 4400 + 512, 0)
        );
    }
}
