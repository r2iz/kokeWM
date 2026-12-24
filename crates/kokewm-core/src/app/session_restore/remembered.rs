// SPDX-License-Identifier: GPL-3.0-or-later
//! What kokeWM remembers of a window for its client's next run, and where that puts the
//! window on the outputs as they are then (ADR-038). Pure: the app reads the window into a
//! [`Remembered`] and applies the [`Place`] it gives.
//!
//! | The monitor it was on | Where the window goes |
//! |---|---|
//! | is there, as it was | exactly where it was, if an output reaches that |
//! | is there, elsewhere or at another size | as far from its corner as it was, inside its usable part (`wm::Home`) |
//! | is away, and no output is where it was | where it was if an output reaches that, else onto the nearest one, as a window whose monitor goes (`app::output`) |
//! | is away, and its place is another output's now | onto the nearest output, as far from its corner as it was from its monitor's, inside its usable part |
//!
//! A window of a monitor that is away has its home there, which the policy takes it back to when
//! the monitor comes.
//!
//! A window that had a home already as it was remembered (its monitor was away then) goes to
//! that home if its monitor is there now, before where it was, in the size mode it was in last.
//!
//! Of two monitors that say they are the same (some have no serial of their own), the one on the
//! connector it was on is meant ([`the_monitor`]).

use koke_geom::{GlobalLogical, Rect};

use crate::app::output::{OutputArea, nearest, taken_in};
use crate::input::OutputId;
use crate::output::configure::HeadIdentity;
use crate::wm::Home;
use crate::wm::ops::{TiledEdges, WindowMode};

/// The farthest an edge of a remembered rectangle may be from the origin: well past what
/// kokeWM places a window at, and small enough that every later sum of such numbers is exact
/// enough. A client may give its window any size.
const FARTHEST: f64 = 1_048_576.0;

/// What is remembered of a window.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Remembered {
    /// Where it was on the monitor it was on, its size mode, and its own size's place.
    pub(crate) place: Home,
    /// Its home on a monitor that was away.
    pub(crate) home: Option<Home>,
    /// The mode it leaves fullscreen to.
    pub(crate) after_fullscreen: WindowMode,
    /// The edges of the output its snap touches, if a move's drop snapped it.
    pub(crate) snapped: Option<TiledEdges>,
    /// The edges the policy said it is tiled at.
    pub(crate) tiled: TiledEdges,
    pub(crate) minimized: bool,
    /// The workspace it was in, if its policy had workspaces on a grid.
    pub(crate) workspace: Option<Workspace>,
}

/// A workspace by what outlives a run: its monitor (`None`: any output may show it) and its
/// cell of the grid, (column, row).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Workspace {
    pub(crate) monitor: Option<HeadIdentity>,
    pub(crate) cell: (u32, u32),
}

/// An output there is, for [`Remembered::place_on`].
#[derive(Clone, Debug)]
pub(crate) struct There<'a> {
    pub(crate) id: OutputId,
    pub(crate) head: &'a HeadIdentity,
    pub(crate) area: OutputArea,
}

/// Where a remembered window goes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Place {
    /// The output it goes onto; `None`: none is there.
    pub(crate) output: Option<OutputId>,
    /// Its frame: at its own size, or its snap's. `None`: it had no size of its own (it
    /// was maximized or fullscreen from its start).
    pub(crate) frame: Option<Rect<f64, GlobalLogical>>,
    /// The size mode it takes.
    pub(crate) mode: WindowMode,
    /// The snap it keeps, with what it goes back to from it.
    pub(crate) snapped: Option<(TiledEdges, Rect<f64, GlobalLogical>)>,
    /// The edges the policy's tiling keeps.
    pub(crate) tiled: Option<TiledEdges>,
    /// Its home on a monitor that is away.
    pub(crate) home: Option<Home>,
}

/// The one of `outputs` that shows the monitor `head`, by the head `of` tells of each: the one
/// on the same connector if several say that they are it.
pub(crate) fn the_monitor<'a, T>(
    head: &HeadIdentity,
    outputs: &'a [T],
    of: impl Fn(&T) -> &HeadIdentity,
) -> Option<&'a T> {
    let exactly = outputs.iter().find(|output| of(output) == head);
    exactly.or_else(|| {
        let mut outputs = outputs.iter();
        outputs.find(|output| of(output).is_same_monitor(head))
    })
}

impl Remembered {
    /// Whether no edge of its rectangles is farther than any window is remembered at.
    pub(crate) fn is_within_bounds(&self) -> bool {
        let homes = std::iter::once(&self.place).chain(&self.home);
        homes
            .flat_map(|home| [Some(home.monitor()), Some(home.recorded()), home.own()])
            .flatten()
            .flat_map(|rect| [rect.left(), rect.top(), rect.width(), rect.height()])
            .all(|edge| edge.abs() <= FARTHEST)
    }

    /// Where the window goes on the `outputs` there are (the module's table).
    pub(crate) fn place_on(&self, outputs: &[There<'_>]) -> Place {
        let on = |home: &Home| the_monitor(home.head(), outputs, |output| output.head);
        let home = self.home.as_ref();
        if let Some((home, output)) = home.and_then(|home| Some((home, on(home)?))) {
            return self.back_home(home, output, outputs);
        }
        match on(&self.place) {
            Some(output) => self.where_it_was(output, outputs),
            None => self.elsewhere(outputs),
        }
    }

    /// On the monitor of its `home`, which is `output` now: as the policy takes a window home,
    /// in the size mode it was in last. Its snap and its tiling were of another monitor.
    fn back_home(&self, home: &Home, output: &There<'_>, outputs: &[There<'_>]) -> Place {
        let own = match home.was() {
            WindowMode::Normal => Some(home.recorded()),
            WindowMode::Maximized | WindowMode::Fullscreen => home.own(),
        };
        Place {
            output: Some(output.id),
            frame: own.map(|own| on_monitor(home, own, output, outputs)),
            mode: self.place.was(),
            snapped: None,
            tiled: None,
            home: None,
        }
    }

    /// On the monitor it was on, which is `output` now.
    fn where_it_was(&self, output: &There<'_>, outputs: &[There<'_>]) -> Place {
        let place = &self.place;
        let as_it_was = output.area.area.size() == place.monitor().size();
        let on = |rect| on_monitor(place, rect, output, outputs);
        // A snap and a tiling are of the size of the area they were made in: on another the
        // window goes back to its own size.
        let was_normal = place.was() == WindowMode::Normal;
        let edges = self.snapped.filter(|_| was_normal);
        let snapped = edges
            .filter(|_| as_it_was)
            .and_then(|edges| Some((edges, on(place.own()?))));
        let own = match place.was() {
            WindowMode::Normal if edges.is_some() && snapped.is_none() => {
                place.own().or(Some(place.recorded()))
            }
            WindowMode::Normal => Some(place.recorded()),
            WindowMode::Maximized | WindowMode::Fullscreen => place.own(),
        };
        Place {
            output: Some(output.id),
            frame: own.map(on),
            mode: place.was(),
            snapped,
            tiled: as_it_was.then_some(self.tiled),
            // It is not on the monitor it was moved off: that one's home stays the window's.
            home: self.home.clone(),
        }
    }

    /// On none of its monitors: see the module's table.
    fn elsewhere(&self, outputs: &[There<'_>]) -> Place {
        let place = &self.place;
        let own = match (place.was(), self.snapped) {
            (WindowMode::Normal, None) => Some(place.recorded()),
            (WindowMode::Normal, Some(_)) => place.own().or(Some(place.recorded())),
            _ => place.own(),
        };
        let rect = own.unwrap_or(place.recorded());
        let areas = areas(outputs);
        let is_taken = areas.iter().any(|o| o.area.intersects(&place.monitor()));
        let taken = if is_taken {
            nearest(rect, &areas).map(|at| (at, inside(place, rect, areas[at])))
        } else {
            taken_in(rect, place.monitor(), &areas)
        };
        Place {
            output: taken.and_then(|(at, _)| Some(outputs.get(at)?.id)),
            frame: own.map(|own| taken.map_or(own, |(_, rect)| rect)),
            mode: place.was(),
            snapped: None,
            tiled: None,
            home: Some(self.home.clone().unwrap_or_else(|| place.clone())),
        }
    }
}

/// The frame `rect` on the monitor of `place`, which is `output` now: where it was if the
/// monitor is as it was and one of `outputs` reaches it there (it may be the place a window
/// goes back to on another monitor, which is away now), else inside what is there.
fn on_monitor(
    place: &Home,
    rect: Rect<f64, GlobalLogical>,
    output: &There<'_>,
    outputs: &[There<'_>],
) -> Rect<f64, GlobalLogical> {
    let there = inside(place, rect, output.area);
    taken_in(there, output.area.area, &areas(outputs)).map_or(there, |(_, rect)| rect)
}

/// The frame `rect`, which was on the monitor of `place`, as far from the corner of `output` and
/// inside its usable part.
fn inside(
    place: &Home,
    rect: Rect<f64, GlobalLogical>,
    output: OutputArea,
) -> Rect<f64, GlobalLogical> {
    let at_own_size = Home::left(
        place.head().clone(),
        place.monitor(),
        rect,
        WindowMode::Normal,
        None,
    );
    at_own_size.place_on(output.area, output.usable, WindowMode::Normal)
}

fn areas(outputs: &[There<'_>]) -> Vec<OutputArea> {
    outputs.iter().map(|output| output.area).collect()
}

/// Windows for the tests of the modules that keep them.
#[cfg(test)]
pub(crate) mod testing {
    use koke_geom::{GlobalLogical, Point, Rect, Size};

    use super::Remembered;
    use crate::output::configure::HeadIdentity;
    use crate::wm::Home;
    use crate::wm::ops::{TiledEdges, WindowMode};

    pub(crate) fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
        Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect")
    }

    pub(crate) fn monitor(serial: &str) -> HeadIdentity {
        HeadIdentity {
            make: "Maker".into(),
            model: "Model".into(),
            serial: serial.into(),
            connector: "DP-1".into(),
        }
    }

    /// A window at its own size, at (`x`, 0) on monitor `A` of 1000x800.
    pub(crate) fn window_at(x: f64) -> Remembered {
        window_on(
            "A",
            rect(0.0, 0.0, 1000.0, 800.0),
            rect(x, 0.0, 300.0, 200.0),
        )
    }

    /// A window at its own size, at `frame` on `monitor` of `area`.
    pub(crate) fn window_on(
        serial: &str,
        area: Rect<f64, GlobalLogical>,
        frame: Rect<f64, GlobalLogical>,
    ) -> Remembered {
        Remembered {
            place: Home::left(monitor(serial), area, frame, WindowMode::Normal, None),
            home: None,
            after_fullscreen: WindowMode::Normal,
            snapped: None,
            tiled: TiledEdges::NONE,
            minimized: false,
            workspace: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{GlobalLogical, Rect};

    use super::testing::{monitor, rect, window_on};
    use super::{Place, Remembered, There};
    use crate::app::output::OutputArea;
    use crate::input::OutputId;
    use crate::output::configure::HeadIdentity;
    use crate::wm::Home;
    use crate::wm::ops::{TiledEdges, WindowMode};

    const LEFT: TiledEdges = TiledEdges {
        left: true,
        right: false,
        top: true,
        bottom: true,
    };

    fn area(x: f64) -> Rect<f64, GlobalLogical> {
        rect(x, 0.0, 1000.0, 800.0)
    }

    /// Output `n`, the monitor `head`, at `area` under a panel of 30.
    fn there(n: u32, head: &HeadIdentity, area: Rect<f64, GlobalLogical>) -> There<'_> {
        There {
            id: OutputId(n),
            head,
            area: OutputArea {
                area,
                usable: rect(
                    area.left(),
                    area.top() + 30.0,
                    area.width(),
                    area.height() - 30.0,
                ),
            },
        }
    }

    /// A window that is `mode` on monitor `A`, with `own` to go back to.
    fn window_as(mode: WindowMode, own: Option<Rect<f64, GlobalLogical>>) -> Remembered {
        let place = Home::left(monitor("A"), area(0.0), area(0.0), mode, own);
        Remembered {
            place,
            ..window_on("A", area(0.0), area(0.0))
        }
    }

    #[test]
    fn a_window_goes_exactly_where_it_was() {
        // Partly off its monitor, and under the panel: where the user put it.
        let frame = rect(-40.0, 10.0, 300.0, 200.0);
        let mut window = window_on("A", area(0.0), frame);
        window.tiled = LEFT;
        let (a, b) = (monitor("A"), monitor("B"));
        let outputs = [there(1, &b, area(1000.0)), there(2, &a, area(0.0))];
        assert_eq!(
            window.place_on(&outputs),
            Place {
                output: Some(OutputId(2)),
                frame: Some(frame),
                mode: WindowMode::Normal,
                snapped: None,
                tiled: Some(LEFT),
                home: None,
            }
        );
    }

    #[test]
    fn a_window_follows_its_monitor_and_stays_inside_it() {
        let window = window_on("A", area(0.0), rect(600.0, 500.0, 300.0, 200.0));
        let a = monitor("A");
        let moved = window.place_on(&[there(1, &a, area(1000.0))]);
        assert_eq!(moved.frame, Some(rect(1600.0, 500.0, 300.0, 200.0)));
        assert_eq!(moved.tiled, Some(TiledEdges::NONE));
        let smaller = rect(0.0, 0.0, 700.0, 500.0);
        let shrunk = window.place_on(&[there(1, &a, smaller)]);
        assert_eq!(shrunk.tiled, None, "a tiling of another area");
        assert_eq!(shrunk.frame, Some(rect(400.0, 300.0, 300.0, 200.0)));
        assert_eq!(shrunk.home, None);
    }

    #[test]
    fn a_window_of_a_monitor_that_is_away_is_reachable_and_has_a_home() {
        let window = window_on("A", area(1000.0), rect(1100.0, 50.0, 300.0, 200.0));
        let b = monitor("B");
        let place = window.place_on(&[there(1, &b, area(0.0))]);
        assert_eq!(place.output, Some(OutputId(1)));
        assert_eq!(place.frame, Some(rect(100.0, 80.0, 300.0, 200.0)));
        assert_eq!(place.home, Some(window.place.clone()));
        let none = window.place_on(&[]);
        assert_eq!(
            (none.output, none.frame),
            (None, Some(window.place.recorded()))
        );
    }

    /// Another desk, or a laptop taken off its dock: what is where the monitor was is another
    /// one, and the window is on that one whole.
    #[test]
    fn a_window_of_an_absent_monitor_is_inside_the_one_in_its_place() {
        let (b, c) = (monitor("B"), monitor("C"));
        let window = window_on(
            "A",
            rect(1920.0, -360.0, 2560.0, 1440.0),
            rect(2000.0, -300.0, 800.0, 600.0),
        );
        let desk = [
            there(1, &b, rect(0.0, 0.0, 1920.0, 1080.0)),
            there(2, &c, rect(1920.0, 0.0, 2560.0, 1440.0)),
        ];
        let place = window.place_on(&desk);
        assert_eq!(place.output, Some(OutputId(2)));
        assert_eq!(place.frame, Some(rect(2000.0, 60.0, 800.0, 600.0)));
        assert_eq!(place.home, Some(window.place.clone()));

        let docked = rect(0.0, 0.0, 2560.0, 1440.0);
        let own = there(1, &b, rect(0.0, 0.0, 1920.0, 1200.0));
        for (was, goes) in [
            (
                rect(1800.0, 1000.0, 700.0, 400.0),
                rect(1220.0, 800.0, 700.0, 400.0),
            ),
            (
                rect(100.0, 100.0, 2400.0, 1300.0),
                rect(0.0, 30.0, 1920.0, 1170.0),
            ),
        ] {
            let place = window_on("A", docked, was).place_on(std::slice::from_ref(&own));
            assert_eq!(place.frame, Some(goes));
            let maximized = Remembered {
                place: Home::left(
                    monitor("A"),
                    docked,
                    docked,
                    WindowMode::Maximized,
                    Some(was),
                ),
                ..window.clone()
            };
            let place = maximized.place_on(std::slice::from_ref(&own));
            assert_eq!(
                (place.mode, place.frame),
                (WindowMode::Maximized, Some(goes))
            );
        }
    }

    #[test]
    fn a_window_that_had_a_home_goes_there_if_its_monitor_is_back() {
        let home = window_on("A", area(0.0), rect(20.0, 40.0, 300.0, 200.0)).place;
        let window = Remembered {
            home: Some(home.clone()),
            ..window_on("B", area(1000.0), rect(1500.0, 50.0, 300.0, 200.0))
        };
        let (a, b) = (monitor("A"), monitor("B"));
        let both = [there(1, &a, area(0.0)), there(2, &b, area(1000.0))];
        let back = window.place_on(&both);
        assert_eq!(back.output, Some(OutputId(1)));
        assert_eq!(back.frame, Some(home.recorded()));
        assert_eq!(back.home, None);
        let still_away = window.place_on(&both[1..]);
        assert_eq!(still_away.output, Some(OutputId(2)));
        assert_eq!(still_away.frame, Some(window.place.recorded()));
        assert_eq!(still_away.home, Some(home));
    }

    #[test]
    fn a_maximized_window_keeps_what_it_goes_back_to() {
        let own = rect(100.0, 100.0, 300.0, 200.0);
        let window = window_as(WindowMode::Maximized, Some(own));
        let a = monitor("A");
        let place = window.place_on(&[there(1, &a, area(1000.0))]);
        assert_eq!(place.mode, WindowMode::Maximized);
        assert_eq!(place.frame, Some(rect(1100.0, 100.0, 300.0, 200.0)));
        // One maximized from its start has no size of its own.
        let place = window_as(WindowMode::Maximized, None).place_on(&[there(1, &a, area(0.0))]);
        assert_eq!((place.mode, place.frame), (WindowMode::Maximized, None));
        let b = monitor("B");
        let place = window_as(WindowMode::Fullscreen, None).place_on(&[there(1, &b, area(0.0))]);
        assert_eq!((place.mode, place.frame), (WindowMode::Fullscreen, None));
        assert!(place.home.is_some());
    }

    /// The window was maximized on a monitor it was dragged to: what it goes back to is on the
    /// one it came from.
    #[test]
    fn what_a_window_goes_back_to_is_reachable() {
        let own = rect(1100.0, 100.0, 300.0, 200.0);
        let (a, b) = (monitor("A"), monitor("B"));
        let both = [there(1, &a, area(0.0)), there(2, &b, area(1000.0))];
        for mode in [WindowMode::Maximized, WindowMode::Fullscreen] {
            let window = window_as(mode, Some(own));
            assert_eq!(window.place_on(&both).frame, Some(own), "as it would");
            let alone = window.place_on(&both[..1]);
            assert_eq!(alone.output, Some(OutputId(1)));
            assert_eq!(alone.frame, Some(rect(700.0, 100.0, 300.0, 200.0)));
        }
        let snapped = Remembered {
            place: Home::left(
                monitor("A"),
                area(0.0),
                rect(0.0, 30.0, 500.0, 770.0),
                WindowMode::Normal,
                Some(own),
            ),
            snapped: Some(LEFT),
            ..window_on("A", area(0.0), own)
        };
        let alone = snapped.place_on(&both[..1]).snapped;
        assert_eq!(alone, Some((LEFT, rect(700.0, 100.0, 300.0, 200.0))));
    }

    /// Its monitor went while it was fullscreen, and it left that on another.
    #[test]
    fn a_window_goes_home_in_the_mode_it_was_in_last() {
        let own = rect(20.0, 40.0, 300.0, 200.0);
        let (a, b) = (monitor("A"), monitor("B"));
        let both = [there(1, &a, area(0.0)), there(2, &b, area(1000.0))];
        let home = |was, rect, own| Some(Home::left(monitor("A"), area(0.0), rect, was, own));
        let normal = Remembered {
            home: home(WindowMode::Fullscreen, area(0.0), Some(own)),
            tiled: LEFT,
            ..window_on("B", area(1000.0), rect(1500.0, 50.0, 300.0, 200.0))
        };
        let back = normal.place_on(&both);
        assert_eq!((back.mode, back.frame), (WindowMode::Normal, Some(own)));
        assert_eq!(back.tiled, None, "a tiling of the other monitor");
        let maximized = Remembered {
            home: home(WindowMode::Normal, own, None),
            place: Home::left(
                monitor("B"),
                area(1000.0),
                area(1000.0),
                WindowMode::Maximized,
                None,
            ),
            ..normal
        };
        let back = maximized.place_on(&both);
        assert_eq!((back.mode, back.frame), (WindowMode::Maximized, Some(own)));
    }

    /// Some monitors have the same placeholder for a serial.
    #[test]
    fn of_two_monitors_that_say_they_are_the_same_the_connector_tells() {
        let on = |connector: &str| HeadIdentity {
            connector: connector.into(),
            ..monitor("0000")
        };
        let frame = rect(1100.0, 50.0, 300.0, 200.0);
        let window = Remembered {
            place: Home::left(on("DP-6"), area(1000.0), frame, WindowMode::Normal, None),
            ..window_on("A", area(0.0), frame)
        };
        let (first, second) = (on("DP-2"), on("DP-6"));
        let both = [there(1, &first, area(0.0)), there(2, &second, area(1000.0))];
        let place = window.place_on(&both);
        assert_eq!(
            (place.output, place.frame),
            (Some(OutputId(2)), Some(frame))
        );
        let moved = window.place_on(&both[..1]);
        assert_eq!(moved.output, Some(OutputId(1)), "on another connector");
        assert_eq!(moved.home, None);
    }

    #[test]
    fn a_window_of_any_size_a_client_gives_it_is_within_bounds_or_not() {
        let window = window_on("A", area(0.0), rect(20.0, 40.0, 300.0, 200.0));
        assert!(window.is_within_bounds());
        let wide = rect(0.0, 0.0, 2_000_000.0, 1.0);
        for home in [
            window_on("A", area(0.0), wide).place,
            window_on("A", wide, area(0.0)).place,
            window_as(WindowMode::Maximized, Some(wide)).place,
        ] {
            let place = Remembered {
                place: home.clone(),
                ..window.clone()
            };
            assert!(!place.is_within_bounds(), "{home:?}");
            let away = Remembered {
                home: Some(home.clone()),
                ..window.clone()
            };
            assert!(!away.is_within_bounds(), "{home:?}");
        }
    }

    #[test]
    fn a_snap_is_kept_where_it_was_made() {
        let half = rect(0.0, 30.0, 500.0, 770.0);
        let own = rect(200.0, 100.0, 300.0, 200.0);
        let window = Remembered {
            place: Home::left(monitor("A"), area(0.0), half, WindowMode::Normal, Some(own)),
            snapped: Some(LEFT),
            ..window_on("A", area(0.0), half)
        };
        let (a, b) = (monitor("A"), monitor("B"));
        let kept = window.place_on(&[there(1, &a, area(0.0))]);
        assert_eq!(kept.frame, Some(half));
        assert_eq!(kept.snapped, Some((LEFT, own)));
        let moved = window.place_on(&[there(1, &a, rect(0.0, 1000.0, 1000.0, 800.0))]);
        assert_eq!(moved.frame, Some(rect(0.0, 1030.0, 500.0, 770.0)));
        let own_there = rect(200.0, 1100.0, 300.0, 200.0);
        assert_eq!(moved.snapped, Some((LEFT, own_there)), "with its monitor");
        for outputs in [
            [there(1, &a, rect(0.0, 0.0, 1200.0, 900.0))],
            [there(1, &b, area(0.0))],
        ] {
            let elsewhere = window.place_on(&outputs);
            assert_eq!(elsewhere.frame, Some(own), "at its own size");
            assert_eq!(elsewhere.snapped, None);
        }
    }
}
