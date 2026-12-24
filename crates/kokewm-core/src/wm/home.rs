// SPDX-License-Identifier: GPL-3.0-or-later
//! A window's home: where it was on a monitor that went away, kept relative to that monitor,
//! so that wherever the monitor comes back (another place in the layout, another scale) the
//! window has a place on it. kokeWM gives a window its home when it moves the window off the
//! monitor that went (`app::output`), and tells the policy where on the monitor, as it is
//! now, the window goes back to (`app::policy::bridge`; ADR-022's dated note, source U).

use koke_geom::{GlobalLogical, Point, Rect, Size};

use super::ops::WindowMode;
use crate::output::configure::HeadIdentity;

/// Where a window was on a monitor that went away: see the module documentation.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Home {
    head: HeadIdentity,
    /// The monitor's logical rectangle when it went.
    monitor: Rect<f64, GlobalLogical>,
    /// The window's frame then.
    rect: Rect<f64, GlobalLogical>,
    /// The window's size mode then.
    was: WindowMode,
    /// What the window went back to then from a maximize, a fullscreen or a snap.
    own: Option<Rect<f64, GlobalLogical>>,
}

impl Home {
    /// The home of a window at `rect` in size mode `was`, going back to `own` (from a
    /// maximize, a fullscreen or a snap), on the monitor `head` of logical rectangle
    /// `monitor` as the monitor went.
    pub(crate) fn left(
        head: HeadIdentity,
        monitor: Rect<f64, GlobalLogical>,
        rect: Rect<f64, GlobalLogical>,
        was: WindowMode,
        own: Option<Rect<f64, GlobalLogical>>,
    ) -> Self {
        Self {
            head,
            monitor,
            rect,
            was,
            own,
        }
    }

    /// The monitor the window was on.
    pub(crate) fn head(&self) -> &HeadIdentity {
        &self.head
    }

    /// Where the window was when its monitor went.
    pub(crate) fn recorded(&self) -> Rect<f64, GlobalLogical> {
        self.rect
    }

    /// The monitor's logical rectangle when it went.
    pub(crate) fn monitor(&self) -> Rect<f64, GlobalLogical> {
        self.monitor
    }

    /// The window's size mode then.
    pub(crate) fn was(&self) -> WindowMode {
        self.was
    }

    /// What the window went back to then from a maximize, a fullscreen or a snap.
    pub(crate) fn own(&self) -> Option<Rect<f64, GlobalLogical>> {
        self.own
    }

    /// Whether `head` shows the monitor the window was on.
    pub(crate) fn is_on(&self, head: &HeadIdentity) -> bool {
        self.head.is_same_monitor(head)
    }

    /// Where the window goes back to, in size mode `now`, on its monitor shown now at `area`
    /// whose windows may use `usable`: maximized, `usable`; fullscreen, `area`; at its own
    /// size, where it was (or where it went back to from the mode it had) as far from the
    /// monitor's corner, no larger than `usable` and inside it. Exactly where it was when the
    /// monitor and the mode are as they were.
    pub(crate) fn place_on(
        &self,
        area: Rect<f64, GlobalLogical>,
        usable: Rect<f64, GlobalLogical>,
        now: WindowMode,
    ) -> Rect<f64, GlobalLogical> {
        if area == self.monitor && now == self.was {
            return self.rect;
        }
        match now {
            WindowMode::Maximized => usable,
            WindowMode::Fullscreen => area,
            WindowMode::Normal => {
                let own = self.own.filter(|_| self.was != WindowMode::Normal);
                let base = self.shifted(own.unwrap_or(self.rect), area);
                let size = Size::new(
                    base.width().min(usable.width()),
                    base.height().min(usable.height()),
                );
                size.and_then(|size| Rect::new(base.origin(), size))
                    .unwrap_or(base)
                    .kept_inside(&usable)
            }
        }
    }

    /// What the window goes back to from a maximize or a fullscreen on its monitor shown now
    /// at `area`: where it was at its own size, as far from the monitor's corner and inside
    /// `area`. None if it had no such place (it went at a mode it had from its start).
    pub(crate) fn own_on(
        &self,
        area: Rect<f64, GlobalLogical>,
    ) -> Option<Rect<f64, GlobalLogical>> {
        let own = match self.was {
            WindowMode::Normal => self.rect,
            WindowMode::Maximized | WindowMode::Fullscreen => self.own?,
        };
        if area == self.monitor {
            return Some(own);
        }
        Some(self.shifted(own, area).kept_inside(&area))
    }

    /// `rect` as far from the corner of the monitor shown at `area` as it was from the
    /// corner of the monitor when it went.
    fn shifted(
        &self,
        rect: Rect<f64, GlobalLogical>,
        area: Rect<f64, GlobalLogical>,
    ) -> Rect<f64, GlobalLogical> {
        let at = Point::new(
            area.left() + rect.left() - self.monitor.left(),
            area.top() + rect.top() - self.monitor.top(),
        );
        Rect::new(at, rect.size()).unwrap_or(rect)
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{GlobalLogical, Point, Rect, Size};

    use super::Home;
    use crate::output::configure::HeadIdentity;
    use crate::wm::ops::WindowMode;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
        Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect")
    }

    fn monitor(serial: &str, connector: &str) -> HeadIdentity {
        HeadIdentity {
            make: "IOC".into(),
            model: "27M2V".into(),
            serial: serial.into(),
            connector: connector.into(),
        }
    }

    /// DP-2 as the user has it: 3840x2160 at 1.5 (2560x1440 logical), right of a 1920 wide
    /// monitor.
    fn dp2() -> Rect<f64, GlobalLogical> {
        rect(1920.0, 0.0, 2560.0, 1440.0)
    }

    /// Its usable part, under a 30 px panel.
    fn usable_of(area: Rect<f64, GlobalLogical>) -> Rect<f64, GlobalLogical> {
        rect(
            area.left(),
            area.top() + 30.0,
            area.width(),
            area.height() - 30.0,
        )
    }

    fn normal_at(rect: Rect<f64, GlobalLogical>) -> Home {
        Home::left(monitor("S", "DP-2"), dp2(), rect, WindowMode::Normal, None)
    }

    #[test]
    fn the_home_is_on_its_monitor_on_any_connector_by_its_serial() {
        let home = normal_at(rect(2000.0, 100.0, 800.0, 600.0));
        assert!(home.is_on(&monitor("S", "DP-2")));
        assert!(home.is_on(&monitor("S", "DP-6")));
        assert!(!home.is_on(&monitor("T", "DP-2")));
        assert_eq!(home.head(), &monitor("S", "DP-2"));
    }

    /// The same frame and mode: exactly where it was, also where `usable` would not hold it
    /// (the panel came since), so that the policy is told what it was told before.
    #[test]
    fn the_same_frame_and_mode_give_where_it_was() {
        let at = rect(2000.0, 10.0, 800.0, 600.0);
        let home = normal_at(at);
        assert_eq!(home.recorded(), at);
        assert_eq!(
            home.place_on(dp2(), usable_of(dp2()), WindowMode::Normal),
            at
        );
    }

    #[test]
    fn a_monitor_back_elsewhere_keeps_the_place_on_it() {
        let home = normal_at(rect(2000.0, 100.0, 800.0, 600.0));
        let left = rect(0.0, 0.0, 2560.0, 1440.0);
        assert_eq!(
            home.place_on(left, usable_of(left), WindowMode::Normal),
            rect(80.0, 100.0, 800.0, 600.0)
        );
    }

    /// DP-2 back at 2 (1920x1080 logical): the window keeps its distance from the corner as
    /// far as it fits, inside the usable part; one larger than it is cut to it.
    #[test]
    fn a_monitor_back_at_another_scale_takes_the_window_inside() {
        let at_two = rect(1920.0, 0.0, 1920.0, 1080.0);
        let usable = usable_of(at_two);
        let home = normal_at(rect(3720.0, 900.0, 800.0, 500.0));
        assert_eq!(
            home.place_on(at_two, usable, WindowMode::Normal),
            rect(3040.0, 580.0, 800.0, 500.0)
        );
        let large = normal_at(rect(2000.0, 100.0, 2400.0, 1300.0));
        assert_eq!(
            large.place_on(at_two, usable, WindowMode::Normal),
            rect(1920.0, 30.0, 1920.0, 1050.0)
        );
    }

    #[test]
    fn a_maximized_or_fullscreen_window_takes_the_monitors_part() {
        let home = normal_at(rect(2000.0, 100.0, 800.0, 600.0));
        let at_two = rect(1920.0, 0.0, 1920.0, 1080.0);
        let usable = usable_of(at_two);
        assert_eq!(home.place_on(at_two, usable, WindowMode::Maximized), usable);
        assert_eq!(
            home.place_on(at_two, usable, WindowMode::Fullscreen),
            at_two
        );
        let maximized = Home::left(
            monitor("S", "DP-2"),
            dp2(),
            usable_of(dp2()),
            WindowMode::Maximized,
            Some(rect(2000.0, 100.0, 800.0, 600.0)),
        );
        assert_eq!(
            maximized.place_on(dp2(), usable_of(dp2()), WindowMode::Maximized),
            usable_of(dp2()),
            "as it was"
        );
    }

    /// Maximized when its monitor went, at its own size now (the user unmaximized it on the
    /// neighbor): where it went back to from the maximize.
    #[test]
    fn a_window_maximized_then_and_normal_now_goes_where_its_own_size_was() {
        let own = rect(2000.0, 100.0, 800.0, 600.0);
        let home = Home::left(
            monitor("S", "DP-2"),
            dp2(),
            usable_of(dp2()),
            WindowMode::Maximized,
            Some(own),
        );
        assert_eq!(
            home.place_on(dp2(), usable_of(dp2()), WindowMode::Normal),
            own
        );
        let without = Home::left(
            monitor("S", "DP-2"),
            dp2(),
            usable_of(dp2()),
            WindowMode::Maximized,
            None,
        );
        assert_eq!(
            without.place_on(dp2(), usable_of(dp2()), WindowMode::Normal),
            usable_of(dp2()),
            "no own size: the frame it had"
        );
    }

    /// What it goes back to from a maximize on its monitor: its own size's place then (or its
    /// frame, if it was at its own size), as far from the corner, inside the monitor; exactly
    /// it on the same frame; none for a window that never had its own size.
    #[test]
    fn the_own_size_on_the_monitor() {
        let own = rect(2000.0, 100.0, 800.0, 600.0);
        let maximized = Home::left(
            monitor("S", "DP-2"),
            dp2(),
            usable_of(dp2()),
            WindowMode::Maximized,
            Some(own),
        );
        assert_eq!(maximized.own_on(dp2()), Some(own));
        let left = rect(0.0, 0.0, 2560.0, 1440.0);
        assert_eq!(
            maximized.own_on(left),
            Some(rect(80.0, 100.0, 800.0, 600.0))
        );
        let small = rect(0.0, 0.0, 1280.0, 720.0);
        assert_eq!(
            maximized.own_on(small),
            Some(rect(80.0, 100.0, 800.0, 600.0))
        );
        let far = Home::left(
            monitor("S", "DP-2"),
            dp2(),
            dp2(),
            WindowMode::Fullscreen,
            Some(rect(4000.0, 1000.0, 400.0, 300.0)),
        );
        assert_eq!(far.own_on(small), Some(rect(880.0, 420.0, 400.0, 300.0)));
        assert_eq!(normal_at(own).own_on(dp2()), Some(own));
        let started = Home::left(
            monitor("S", "DP-2"),
            dp2(),
            dp2(),
            WindowMode::Fullscreen,
            None,
        );
        assert_eq!(started.own_on(dp2()), None);
    }
}
