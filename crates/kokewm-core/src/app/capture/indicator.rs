// SPDX-License-Identifier: GPL-3.0-or-later
//! The capture indicator (m6-plan 4.6 and 3 の 41, X5; ADR-010's M6 addendum): while
//! anything captures — a session of ext-image-copy-capture (a cursor session among them), a
//! submitted screencopy frame, a screen cast of the ScreenCast face, or a window shot of
//! `kokectl screenshot window` from its request until it is written or failed
//! (judgment-log 149.8) — every output shows a red badge
//! at its top-right corner, on its scanout alone (`elements::scanout`: no capture shows it),
//! unless `[capture] indicator = "none"` (the count still includes them). `kokectl debug
//! capture` lists the sessions alone: a window shot is not one.
//!
//! While a remote desktop session may act (`app::remote_desktop`), or a program has the
//! user's input (`app::input_capture`), the badge is amber instead and shows whatever the
//! configuration says: who acts matters more than who looks (ADR-042).
//!
//! - The badge follows the captures whenever the loop owner takes the redraw requests, before
//!   it draws the outputs' frames ([`State::follow_capture_indicator`] in
//!   `State::take_redraw`): a badge that comes or goes (the last capture ended, or the
//!   configuration changed) asks every output for a frame in that take, whose damage is the
//!   badge's place (it is an element of the outputs' scenes: the damage tracker draws the
//!   scene under it again), and is told in an INFO line. No capture's offscreen has anything
//!   new to draw for it. A capture that ends after that take, in the flush (a session or a
//!   cast whose source went), leaves the badge behind ([`State::capture_indicator_behind`]):
//!   the loop owner then wakes for another iteration.
//! - An output that shows the badge scans no client buffer out directly (the plane policy's
//!   `Indicator` row, m6-plan 4.12): a plane would cover it, or show without it.
//! - `kokectl events`' `capture` kind tells the same count ([`State::captures_running`]).

use koke_geom::{GlobalLogical, Point, Rect};
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::Id;

use crate::app::State;
use crate::config::IndicatorStyle;
use crate::elements::scene::SceneIndicator;
use crate::input::OutputId;

/// The badge's radius, in logical pixels: a circle of 24 (m6-plan 4.6; inferred).
const RADIUS: f64 = 12.0;

/// How far the badge's circle lies from the output's top and right edges, in logical pixels
/// (inferred).
const MARGIN: f64 = 12.0;

/// The badge's color: an opaque red, premultiplied, in the blend space (SDR's red at SDR
/// white on an HDR output; inferred).
const COLOR: Color32F = Color32F::new(0.9, 0.1, 0.1, 1.0);

/// The badge's color while someone else acts on the desktop: an opaque amber.
const CONTROL_COLOR: Color32F = Color32F::new(1.0, 0.6, 0.0, 1.0);

/// What the badge tells.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Badge {
    /// Something captures the screen.
    Captured,
    /// The input goes another way than usual: a remote desktop session may act, or a program
    /// has the user's.
    Controlled,
}

impl Badge {
    fn color(self) -> Color32F {
        match self {
            Self::Captured => COLOR,
            Self::Controlled => CONTROL_COLOR,
        }
    }
}

/// The badge that shows, and its element's identity.
#[derive(Debug)]
pub(crate) struct CaptureIndicator {
    /// The badge the outputs' scenes carry.
    shown: Option<Badge>,
    id: Id,
}

impl Default for CaptureIndicator {
    fn default() -> Self {
        Self {
            shown: None,
            id: Id::new(),
        }
    }
}

/// The center and the radius of the badge on an output of `area` (its logical rectangle):
/// `MARGIN` in from its top and right edges.
pub(crate) fn badge_circle(area: &Rect<f64, GlobalLogical>) -> (Point<f64, GlobalLogical>, f64) {
    let center = Point::new(area.right() - MARGIN - RADIUS, area.top() + MARGIN + RADIUS);
    (center, RADIUS)
}

impl State {
    /// How many captures run: the capture sessions kokeWM holds (ext-image-copy-capture's,
    /// the cursor's included), submitted screencopies, the screen casts of the ScreenCast face,
    /// the window shots under way and the desktop pictures an agent asked for.
    pub(crate) fn captures_running(&self) -> usize {
        self.capture.sessions.len()
            + self.capture.cursor_sessions.len()
            + self.capture.screencopy.running()
            + self.casts_running()
            + self.window_shots_under_way()
            + self.desktop_pictures_under_way()
    }

    /// The badge wanted now: a remote desktop session's or an input capture's, else the
    /// screen captures' if the configuration shows it.
    fn indicator_wanted(&self) -> Option<Badge> {
        if self.remotely_controlled() || self.captures_input() {
            return Some(Badge::Controlled);
        }
        let shows = self.config().capture.indicator == IndicatorStyle::Badge;
        (shows && self.captures_running() > 0).then_some(Badge::Captured)
    }

    /// Whether the badge no longer follows the captures and the configuration: a capture
    /// ended after the loop owner took the redraw requests (in the flush, a session or a cast
    /// whose source went). The loop owner then iterates again, whose take follows them.
    pub(crate) fn capture_indicator_behind(&self) -> bool {
        self.indicator_wanted() != self.capture.indicator.shown
    }

    /// Makes the badge follow the captures and the configuration (each time the redraw
    /// requests are taken): one that comes or goes asks every output for a frame and is told
    /// in an INFO line.
    pub(in crate::app) fn follow_capture_indicator(&mut self) {
        let running = self.captures_running();
        let wanted = self.indicator_wanted();
        if wanted == self.capture.indicator.shown {
            return;
        }
        self.capture.indicator.shown = wanted;
        tracing::info!(
            shown = wanted.is_some(),
            captures = running,
            controlled = wanted == Some(Badge::Controlled),
            "capture indicator"
        );
        self.redraw_scanout();
    }

    /// The badge the outputs show, if one.
    pub(crate) fn capture_indicator_shown(&self) -> Option<Badge> {
        self.capture.indicator.shown
    }

    /// The badge of output `id`'s scene while it shows; `None` otherwise, or for an output
    /// not in the table.
    pub(crate) fn scene_indicator(&self, id: OutputId) -> Option<SceneIndicator> {
        self.indicator_on(&self.output_frame(id)?.logical_rect())
    }

    /// The badge on a screen of `area` while it shows.
    pub(crate) fn indicator_on(&self, area: &Rect<i32, GlobalLogical>) -> Option<SceneIndicator> {
        let badge = self.capture.indicator.shown?;
        let (center, radius) = badge_circle(&area.to_f64());
        Some(SceneIndicator {
            id: self.capture.indicator.id.clone(),
            center,
            radius,
            color: badge.color(),
        })
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{GlobalLogical, Rect};

    use super::{MARGIN, RADIUS, badge_circle};

    /// m6-plan 4.6: a circle of 24 logical px at the output's top-right corner, `MARGIN` in
    /// from its edges, wherever the output lies in the layout.
    #[test]
    fn the_badge_sits_at_the_outputs_top_right() {
        for (x, y, w, h) in [(0.0, 0.0, 1920.0, 1080.0), (1920.0, -200.0, 1280.0, 720.0)] {
            let area = Rect::<f64, GlobalLogical>::from_edges(x, y, x + w, y + h).unwrap();
            let (center, radius) = badge_circle(&area);
            assert_eq!(radius * 2.0, 24.0);
            assert_eq!(center.x() + radius, x + w - MARGIN, "{area:?}");
            assert_eq!(center.y() - radius, y + MARGIN, "{area:?}");
            assert_eq!(RADIUS, radius);
        }
    }
}
