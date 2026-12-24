// SPDX-License-Identifier: GPL-3.0-or-later
//! Wayfire's switcher, 2D (m4-plan E13; ADR-027 decision 9): Alt+Tab (Alt+Shift+Tab back)
//! goes through the windows of the output under the pointer while Alt is held, from
//! Wayfire's values (`speed = 500ms circle`, `view_thumbnail_scale = 1.0`; the 3D look,
//! `view_thumbnail_rotation`, is E13b's).
//!
//! The windows (all of the output's: shown, minimized, hidden by the policy or by their
//! group, front to back as they were when it opened) are drawn small on a row across the
//! middle of the output, each from its thumbnail, the one chosen in the middle at full
//! brightness, the others dimmed; the desktop behind is dimmed. The row slides to the window
//! chosen and the mode fades in over `speed`. Letting the modifier go asks the policy to
//! activate the window chosen (`Request::Activate` with the source SWITCHER), which shows
//! it as an activation does (unminimized, its group shown); the mode closes at once, so
//! that the keys typed next reach the window. A window that goes (or leaves the output)
//! while it is open leaves the row, which slides to where the window chosen is then; with
//! none left, it closes without a choice (J-1261).
//!
//! The sizes and the dimming are inferred (Wayfire's code, MIT, was not read; its values
//! do not give them): each window fits a box of 30% of the output's width and 40% of its
//! height (times `view_thumbnail_scale`), never larger than it is; the boxes are 20 logical
//! pixels apart; the windows not chosen are at 0.7 of their brightness and the desktop at
//! 0.6.

use std::time::Duration;

use koke_anim::{Anim, Curve};
use koke_geom::{GlobalLogical, Point, Rect};
use koke_time::{Clock as _, MonoTime};

use smithay::input::keyboard::Keysym;

use super::expo::Mapping;
use super::fast_switcher::Round;
use super::{Choice, Mode, ModeKey, Picked, Switcher};
use crate::app::State;
use crate::app::effects::Effect as HeavyEffect;
use crate::elements::scene::SceneOverview;
use crate::input::binding::Action;
use crate::wm::WindowId;

/// Wayfire's `speed`: the fade in and the slide of the row (circle).
pub(super) const SPEED: Duration = Duration::from_millis(500);
/// Wayfire's `view_thumbnail_scale`.
pub(super) const THUMBNAIL_SCALE: f64 = 1.0;
/// The box a window fits in, as shares of the output's width and height (inferred).
const BOX: (f64, f64) = (0.3, 0.4);
/// Logical pixels between the boxes (inferred).
const GAP: f64 = 20.0;
/// The brightness of the windows not chosen (inferred).
pub(super) const DIMMED: f64 = 0.7;
/// How opaque the black over the desktop is once the switcher faded in (inferred: the
/// desktop at 0.6 of its brightness).
pub(super) const BACKDROP: f32 = 0.4;

/// How the switcher shows at a time: how far it faded in, and where the row is (the index
/// of the window in the middle, fractional while it slides).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(super) struct SwitcherLook {
    pub(super) presence: f64,
    pub(super) scroll: f64,
}

/// The motions of a switcher on an output of logical `area`.
#[derive(Debug)]
pub(super) struct Row {
    area: Rect<f64, GlobalLogical>,
    presence: Anim<f64>,
    scroll: Anim<f64>,
}

impl Row {
    /// A row on `area` fading in at `now`, on the window at `at`.
    pub(super) fn open(area: Rect<f64, GlobalLogical>, at: usize, now: MonoTime) -> Self {
        let at = at as f64;
        Self {
            area,
            presence: Anim::new(0.0, 1.0, now, SPEED, Curve::wf_circle()),
            scroll: Anim::new(at, at, now, SPEED, Curve::wf_circle()),
        }
    }

    /// The row slides to the window at `at` from `now`.
    pub(super) fn slide_to(&mut self, at: usize, now: MonoTime) {
        self.scroll.retarget(at as f64, now);
    }

    /// At `now`, `gone` windows left the row before the one it was on (or with it): the
    /// windows after them stay where they are drawn, and the row slides to the window at
    /// `at` of those left (J-1261).
    pub(super) fn close_up(&mut self, gone: usize, at: usize, now: MonoTime) {
        let (value, velocity) = (self.scroll.sample(now), self.scroll.velocity(now));
        self.scroll = Anim::continuing(
            value - gone as f64,
            velocity,
            at as f64,
            now,
            SPEED,
            Curve::wf_circle(),
        );
    }

    /// How it shows at `t`.
    pub(super) fn look(&self, t: MonoTime) -> SwitcherLook {
        SwitcherLook {
            presence: self.presence.sample(t),
            scroll: self.scroll.sample(t),
        }
    }

    /// Whether it fades or slides at `t`.
    pub(super) fn moving(&self, t: MonoTime) -> bool {
        !self.presence.is_done(t) || !self.scroll.is_done(t)
    }

    /// The map of a window whose frame rests at `rest` onto its place on the row, the
    /// `index`-th window, as the row is at `look`: the window fits its box (never larger),
    /// in the middle of the box, the box of the row's `scroll` in the middle of the output.
    pub(super) fn place(
        &self,
        index: usize,
        rest: Rect<f64, GlobalLogical>,
        look: SwitcherLook,
    ) -> Mapping {
        let area = self.area;
        let (bw, bh) = (
            area.width() * BOX.0 * THUMBNAIL_SCALE,
            area.height() * BOX.1 * THUMBNAIL_SCALE,
        );
        let fit = [1.0, bw / rest.width(), bh / rest.height()]
            .into_iter()
            .filter(|k| k.is_finite())
            .fold(f64::INFINITY, f64::min);
        let middle = Point::<f64, GlobalLogical>::new(
            area.left() + area.width() / 2.0 + (index as f64 - look.scroll) * (bw + GAP),
            area.top() + area.height() / 2.0,
        );
        let corner = Point::<f64, GlobalLogical>::new(
            middle.x() - rest.width() * fit / 2.0,
            middle.y() - rest.height() * fit / 2.0,
        );
        Mapping {
            scale: fit,
            offset: Point::new(
                corner.x() - rest.left() * fit,
                corner.y() - rest.top() * fit,
            ),
        }
    }
}

impl State {
    /// Wayfire's switcher binding (Alt+Tab, `backward`: Alt+Shift+Tab) was pressed (outside
    /// the mode): it opens on the output under the pointer (else the focused window's) on
    /// the window next to the focused one (before it), unless the output has no window.
    pub(crate) fn switch(&mut self, backward: bool) {
        let Some(output) = self.pointer_output().or_else(|| {
            self.windows
                .focus()
                .and_then(|id| self.windows.output_of(id))
        }) else {
            return;
        };
        let order = self.windows.on_output(output);
        if order.is_empty() {
            return;
        }
        let Some(area) = self.output_frame(output).map(|f| f.logical_rect().to_f64()) else {
            return;
        };
        // Its trial lets it, or it does not open (ADR-027 decisions 12, 13; while it may not
        // run, Alt+Tab is the policy's: `State::follow_switcher_keys`).
        if !self.admit_heavy(HeavyEffect::Switcher, self.clock.now()) {
            return;
        }
        let held = self.held_modifiers();
        self.open_overview(Mode::Switcher, output, None);
        if self.overview_shown() != Some((Mode::Switcher, output)) {
            return;
        }
        let passed = self.passed_over(&order);
        let mut round = Round::new(order, self.windows.focus(), held);
        round.step(backward, &passed);
        let now = self.clock.now();
        let row = Row::open(area, round.at(), now);
        self.overview.switcher = Some(Switcher { round, row });
        self.overview.machine.opened();
        self.redraw_moved();
    }

    /// A key the switcher owns: the release of the modifiers that hold it chooses the
    /// window it is on; its bindings' keys go on (or back); Escape closes it without a
    /// choice.
    pub(super) fn switcher_key(&mut self, key: &ModeKey) {
        self.switchers_follow_windows();
        let Some(switcher) = &self.overview.switcher else {
            return;
        };
        if !switcher.round.held_by(key.mods) {
            match switcher.round.chosen() {
                Some(window) => self.choose_overview(Choice::Window {
                    window,
                    picked: Picked::Switcher,
                }),
                None => self.cancel_overview(),
            }
            return;
        }
        if !key.pressed {
            return;
        }
        if key.syms.contains(&Keysym::Escape) {
            self.cancel_overview();
            return;
        }
        let step = self
            .config_bindings()
            .table
            .find(&key.input(), |_| true)
            .and_then(|binding| match binding.action {
                Action::Switcher { backward } => Some(backward),
                _ => None,
            });
        let now = self.clock.now();
        let passed = self.passed_over(switcher.round.order());
        if let (Some(backward), Some(switcher)) = (step, &mut self.overview.switcher) {
            switcher.round.step(backward, &passed);
            switcher.row.slide_to(switcher.round.at(), now);
            self.redraw_moved();
        }
    }

    /// What the switcher draws for the frame of `target`: the desktop dimmed, and its
    /// windows on the row, the chosen one at full brightness, faded in as far as it is.
    pub(super) fn switcher_scene(&mut self, target: MonoTime) -> Option<SceneOverview> {
        let switcher = self.overview.switcher.as_ref()?;
        let look = switcher.row.look(target);
        let at = switcher.round.at();
        let placed: Vec<(WindowId, usize)> = switcher
            .round
            .order()
            .iter()
            .copied()
            .enumerate()
            .map(|(index, id)| (id, index))
            .collect();
        let presence = look.presence.clamp(0.0, 1.0) as f32;
        let mut windows = Vec::new();
        // The chosen window in front, the others by their distance from it.
        let mut by_distance = placed;
        by_distance.sort_by_key(|&(_, index)| index.abs_diff(at));
        for (id, index) in by_distance {
            let Some(rest) = self.windows.rect(id) else {
                continue;
            };
            let row = &self.overview.switcher.as_ref()?.row;
            let map = row.place(index, rest, look);
            let light = if index == at { 1.0 } else { DIMMED as f32 } * presence;
            let tint = [light, light, light, presence];
            windows.extend(self.miniature(id, rest.origin(), map, tint, 0));
        }
        Some(SceneOverview {
            backdrop: Some(self.overview_backdrop([0.0, 0.0, 0.0, BACKDROP * presence])),
            windows,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_geom::{GlobalLogical, Point, Rect, Size};
    use koke_time::MonoTime;

    use super::{Row, SPEED, SwitcherLook};

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
        Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect")
    }

    fn at(ms: u64) -> MonoTime {
        MonoTime::ORIGIN
            .checked_add(Duration::from_millis(ms))
            .expect("a time")
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    /// m4-plan E13's row on a 2000x1000 output at (1000, 0): the chosen window fits a box of
    /// 600x400 in the middle of the output, never larger than it is; the next is a box and a
    /// gap of 20 to the right, the one before to the left.
    #[test]
    fn the_chosen_window_fits_its_box_in_the_middle() {
        let area = rect(1000.0, 0.0, 2000.0, 1000.0);
        let row = Row::open(area, 1, at(0));
        let look = SwitcherLook {
            presence: 1.0,
            scroll: 1.0,
        };
        let wide = rect(1200.0, 100.0, 1200.0, 400.0);
        let drawn = row.place(1, wide, look).apply_rect(wide).expect("a rect");
        assert!(close(drawn.width(), 600.0) && close(drawn.height(), 200.0));
        assert!(close(drawn.left(), 1700.0) && close(drawn.top(), 400.0));
        let small = rect(1000.0, 0.0, 100.0, 50.0);
        let drawn = row.place(2, small, look).apply_rect(small).expect("a rect");
        assert!(close(drawn.width(), 100.0), "never larger than it is");
        assert!(close(drawn.left() + 50.0, 2000.0 + 620.0));
        let drawn = row.place(0, small, look).apply_rect(small).expect("a rect");
        assert!(close(drawn.left() + 50.0, 2000.0 - 620.0));
    }

    /// The switcher fades in over `speed` (500 ms circle), and its row slides to the window
    /// chosen over the same time, from where it is.
    #[test]
    fn the_row_fades_in_and_slides_to_the_window_chosen() {
        let mut row = Row::open(rect(0.0, 0.0, 1920.0, 1080.0), 0, at(0));
        assert_eq!(row.look(at(0)).presence, 0.0);
        let half = row.look(at(250));
        assert!(half.presence > 0.5 && half.presence < 1.0, "{half:?}");
        assert!(row.moving(at(499)));
        let end = at(0).checked_add(SPEED).expect("a time");
        assert_eq!(row.look(end).presence, 1.0);
        assert!(!row.moving(end));
        row.slide_to(3, at(600));
        let sliding = row.look(at(700)).scroll;
        assert!(sliding > 0.0 && sliding < 3.0);
        assert!(row.moving(at(1099)));
        assert_eq!(row.look(at(1100)).scroll, 3.0);
    }
}
