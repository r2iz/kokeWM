// SPDX-License-Identifier: GPL-3.0-or-later
//! Where each window opens from (m7-plan 4.4's launch origin, 12 の 8, CX1-5): the point an
//! opening effect starts at, tied to the window and its map generation.
//!
//! An activation request whose token named a press ([`super::press`]) for a window that has
//! not mapped yet waits with the window; the window's opening (OPEN's start, at its map)
//! takes the origin once: the press's point and velocity, else the middle of the rectangle a
//! taskbar shows the window in (`set_rectangle`), else the window's middle, still. An
//! activation that comes once the window mapped changes nothing (an effect under way does not
//! go back); an unmap ends the generation, and the next map takes a new origin.

use std::collections::BTreeMap;

use koke_geom::{GlobalLogical, Point, Rect};

use super::press::{PressKind, PressPoint};
use crate::wm::WindowId;

/// Where a window's opening starts from: plain data for the opening effect (no fx type).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct LaunchOrigin {
    /// The window's map that took it: 1 for its first, one more for each map after an unmap.
    pub(crate) generation: u32,
    /// The point on the desktop.
    pub(crate) at: Point<f64, GlobalLogical>,
    /// Logical px a second, across and down (0 but for a press's).
    pub(crate) velocity: [f64; 2],
    /// What gave it.
    pub(crate) from: OriginFrom,
}

/// What gave a [`LaunchOrigin`], in the order they are tried (12 の 8).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum OriginFrom {
    /// The press the activation token named.
    Press(PressKind),
    /// The rectangle a taskbar shows the window in (`set_rectangle`): its middle.
    Hint,
    /// The window's own middle.
    Window,
}

/// The windows' launch origins: those that wait for their window's map, and those taken.
#[derive(Debug, Default)]
pub(crate) struct Launches {
    /// The press of the latest activation of each window that has not mapped since.
    waiting: BTreeMap<WindowId, (PressKind, PressPoint)>,
    /// The origin each mapped window's opening took.
    taken: BTreeMap<WindowId, LaunchOrigin>,
    /// How many times each window mapped.
    maps: BTreeMap<WindowId, u32>,
}

impl Launches {
    /// An activation of `window` named the press `press`: it waits for the window's map if the
    /// window is not `mapped`; else it is too late (the opening took its origin).
    pub(crate) fn requested(
        &mut self,
        window: WindowId,
        press: (PressKind, PressPoint),
        mapped: bool,
    ) {
        if !mapped {
            self.waiting.insert(window, press);
        }
    }

    /// `window` maps and opens: the origin of this map, taken once (a second call for the
    /// same map gives the same). `hint` and `middle` are the fallbacks, tried in order.
    pub(crate) fn open(
        &mut self,
        window: WindowId,
        hint: Option<Rect<f64, GlobalLogical>>,
        middle: Option<Rect<f64, GlobalLogical>>,
    ) -> Option<LaunchOrigin> {
        if let Some(taken) = self.taken.get(&window) {
            return Some(*taken);
        }
        let generation = {
            let maps = self.maps.entry(window).or_default();
            *maps = maps.saturating_add(1);
            *maps
        };
        let middle_of = |r: Rect<f64, GlobalLogical>| {
            Point::new(r.left() + r.width() / 2.0, r.top() + r.height() / 2.0)
        };
        let (at, velocity, from) = match self.waiting.remove(&window) {
            Some((kind, press)) => (press.at, press.velocity, OriginFrom::Press(kind)),
            None => match (hint, middle) {
                (Some(hint), _) => (middle_of(hint), [0.0, 0.0], OriginFrom::Hint),
                (None, Some(window)) => (middle_of(window), [0.0, 0.0], OriginFrom::Window),
                (None, None) => return None,
            },
        };
        let origin = LaunchOrigin {
            generation,
            at,
            velocity,
            from,
        };
        self.taken.insert(window, origin);
        Some(origin)
    }

    /// The origin `window`'s current map took, if it opened.
    pub(crate) fn taken(&self, window: WindowId) -> Option<LaunchOrigin> {
        self.taken.get(&window).copied()
    }

    /// `window` unmapped: its map's generation ends.
    pub(crate) fn unmapped(&mut self, window: WindowId) {
        self.taken.remove(&window);
    }

    /// Keeps only the windows `known` knows (the others went).
    pub(crate) fn retain(&mut self, known: impl Fn(WindowId) -> bool) {
        self.waiting.retain(|&w, _| known(w));
        self.taken.retain(|&w, _| known(w));
        self.maps.retain(|&w, _| known(w));
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{GlobalLogical, Point, Rect, Size};

    use super::{LaunchOrigin, Launches, OriginFrom};
    use crate::app::activation::press::{PressKind, PressPoint};
    use crate::wm::WindowId;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
        Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect")
    }

    fn press(x: f64) -> (PressKind, PressPoint) {
        (
            PressKind::Pointer,
            PressPoint {
                at: Point::new(x, 7.0),
                velocity: [3.0, 4.0],
            },
        )
    }

    fn window() -> WindowId {
        WindowId::from_parts(4, 1)
    }

    /// 12 の 8's order: the press, else the taskbar's rectangle's middle, else the window's.
    #[test]
    fn the_origin_is_the_press_then_the_hint_then_the_window() {
        let w = window();
        let (hint, middle) = (
            Some(rect(0.0, 100.0, 20.0, 10.0)),
            Some(rect(40.0, 40.0, 100.0, 50.0)),
        );
        let mut launches = Launches::default();
        launches.requested(w, press(5.0), false);
        let origin = launches.open(w, hint, middle).expect("an origin");
        assert_eq!(
            origin,
            LaunchOrigin {
                generation: 1,
                at: Point::new(5.0, 7.0),
                velocity: [3.0, 4.0],
                from: OriginFrom::Press(PressKind::Pointer),
            }
        );
        launches.unmapped(w);
        let origin = launches.open(w, hint, middle).expect("an origin");
        assert_eq!(
            (origin.at, origin.from),
            (Point::new(10.0, 105.0), OriginFrom::Hint)
        );
        launches.unmapped(w);
        let origin = launches.open(w, None, middle).expect("an origin");
        assert_eq!(
            (origin.at, origin.velocity, origin.from),
            (Point::new(90.0, 65.0), [0.0, 0.0], OriginFrom::Window)
        );
        assert_eq!(origin.generation, 3);
    }

    /// CX1-5: the origin is taken once per map generation; an activation once the window
    /// mapped changes nothing, and a remap takes a new one.
    #[test]
    fn the_origin_is_taken_once_per_map_generation() {
        let w = window();
        let middle = Some(rect(0.0, 0.0, 10.0, 10.0));
        let mut launches = Launches::default();
        launches.requested(w, press(5.0), false);
        let first = launches.open(w, None, middle).expect("an origin");
        launches.requested(w, press(50.0), true);
        assert_eq!(launches.open(w, None, middle), Some(first), "taken once");
        assert_eq!(launches.taken(w), Some(first));

        launches.unmapped(w);
        assert_eq!(launches.taken(w), None);
        launches.requested(w, press(60.0), false);
        let second = launches.open(w, None, middle).expect("an origin");
        assert_eq!((second.generation, second.at), (2, Point::new(60.0, 7.0)));
    }

    /// A window that went keeps nothing.
    #[test]
    fn a_window_that_went_keeps_no_origin() {
        let w = window();
        let mut launches = Launches::default();
        launches.requested(w, press(5.0), false);
        launches.retain(|_| false);
        let origin = launches.open(w, None, Some(rect(0.0, 0.0, 2.0, 2.0)));
        assert_eq!(
            origin.map(|o| (o.generation, o.from)),
            Some((1, OriginFrom::Window))
        );
    }
}
