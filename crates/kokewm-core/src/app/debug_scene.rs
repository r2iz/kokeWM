// SPDX-License-Identifier: GPL-3.0-or-later
//! The debug scene of both backends (M1b 4.5; M2 replaces it): what the `--debug-*` flags
//! draw above the windows, as overlays of the output's `SceneSnapshot`.
//!
//! Front to back: the moving inverted rectangle, the still one, then the HDR pattern.
//! Everything is a pure function of the output's frame and of the time since the scene
//! started; the moving rectangle follows a scripted path.

mod pattern;

use std::time::Duration;

use koke_geom::{GlobalLogical, OutputFrame, Point, Rect, Size};

use super::cli::DebugOptions;
use crate::elements::effect::BackdropEffect;
use crate::elements::scene::{OverlayKey, SceneBackdrop, SceneOverlay, SceneSnapshot};
pub(crate) use pattern::PatternColor;
use pattern::hdr_pattern;

/// How fast the scripted path runs, in logical pixels per second: a few pixels per frame
/// at any refresh, so that every frame moves the rectangle.
const PATH_SPEED: f64 = 400.0;

/// The overlay keys of the scene's parts; the pattern's solids take [`PATTERN_KEYS`] and up.
const MOVING_KEY: OverlayKey = OverlayKey(2);
const STILL_KEY: OverlayKey = OverlayKey(3);
const PATTERN_KEYS: u64 = 16;

/// What the `--debug-*` flags draw.
#[derive(Debug)]
pub(crate) struct DebugScene {
    /// `--debug-invert`.
    still: Option<Rect<i32, GlobalLogical>>,
    /// `--debug-invert-moving`.
    moving: Option<Size<i32, GlobalLogical>>,
    /// `--debug-hdr-pattern`: the output it is made for.
    pattern: Option<PatternColor>,
}

impl DebugScene {
    /// How often a scene that moves wakes the event loop at least, so that it keeps moving
    /// when a frame changed nothing (and so no flip or frame callback follows).
    pub(crate) const TICK: Duration = Duration::from_millis(16);

    /// The scene of `options`; the HDR pattern is made for `pattern`.
    pub(crate) fn new(options: &DebugOptions, pattern: PatternColor) -> Self {
        Self {
            still: options.invert,
            moving: options.invert_moving,
            pattern: options.hdr_pattern.then_some(pattern),
        }
    }

    /// Whether the scene moves (the moving rectangle): the output is then drawn again every
    /// refresh.
    pub(crate) fn is_animated(&self) -> bool {
        self.moving.is_some()
    }

    /// Adds the scene at `t` (since the scene started) to `snapshot`, the scene of the
    /// output `out`: its overlays after the snapshot's own.
    pub(crate) fn add_to(&mut self, snapshot: &mut SceneSnapshot, out: &OutputFrame, t: Duration) {
        let area = out.logical_rect();
        if let Some(size) = self.moving {
            let on_path = scripted_path(area, t);
            snapshot
                .overlays
                .push(inverted(MOVING_KEY, centered(on_path, size)));
        }
        if let Some(rect) = self.still {
            snapshot.overlays.push(inverted(STILL_KEY, rect.to_f64()));
        }
        if let Some(color) = &self.pattern {
            let patches = hdr_pattern(area, color, PATTERN_KEYS);
            snapshot
                .overlays
                .extend(patches.into_iter().map(|p| SceneOverlay::Solid(p.solid)));
        }
    }
}

/// An inverting backdrop over `rect`.
fn inverted(key: OverlayKey, rect: Rect<f64, GlobalLogical>) -> SceneOverlay {
    SceneOverlay::Backdrop(SceneBackdrop {
        key,
        rect,
        effect: BackdropEffect::Invert,
    })
}

/// Where the scripted path is at `t`: clockwise around the rectangle inset by an eighth of
/// `area` on every side, from its top-left corner, at [`PATH_SPEED`].
pub(crate) fn scripted_path(
    area: Rect<i32, GlobalLogical>,
    t: Duration,
) -> Point<f64, GlobalLogical> {
    let (w, h) = (
        f64::from(area.width()) * 0.75,
        f64::from(area.height()) * 0.75,
    );
    let left = f64::from(area.left()) + f64::from(area.width()) / 8.0;
    let top = f64::from(area.top()) + f64::from(area.height()) / 8.0;
    let perimeter = 2.0 * (w + h);
    if perimeter <= 0.0 {
        return Point::new(left, top);
    }
    let s = (t.as_secs_f64() * PATH_SPEED) % perimeter;
    let (x, y) = if s < w {
        (s, 0.0)
    } else if s < w + h {
        (w, s - w)
    } else if s < 2.0 * w + h {
        (w - (s - w - h), h)
    } else {
        (0.0, h - (s - 2.0 * w - h))
    };
    Point::new(left + x, top + y)
}

/// The rectangle of `size` centered on `p`.
fn centered(
    p: Point<f64, GlobalLogical>,
    size: Size<i32, GlobalLogical>,
) -> Rect<f64, GlobalLogical> {
    let (w, h) = (f64::from(size.w()), f64::from(size.h()));
    Rect::new(
        Point::new(p.x() - w / 2.0, p.y() - h / 2.0),
        Size::new(w, h).expect("a positive size"),
    )
    .expect("a finite rectangle")
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_geom::{GlobalLogical, OutputFrame, Point, Rect, Scale120, Size, Transform};

    use super::{DebugScene, PATH_SPEED, PatternColor, scripted_path};
    use crate::app::cli::DebugOptions;
    use crate::elements::effect::BackdropEffect;
    use crate::elements::scene::{SceneOverlay, SceneSnapshot};

    fn frame(w: i32, h: i32, wire: u32) -> OutputFrame {
        OutputFrame::new(
            Point::new(0, 0),
            Size::new(w, h).expect("a valid size"),
            Scale120::from_wire(wire).expect("a valid scale"),
            Transform::Normal,
        )
        .expect("a valid output frame")
    }

    fn area(x: i32, y: i32, w: i32, h: i32) -> Rect<i32, GlobalLogical> {
        Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect")
    }

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    fn distance(a: Point<f64, GlobalLogical>, b: Point<f64, GlobalLogical>) -> f64 {
        (a.x() - b.x()).hypot(a.y() - b.y())
    }

    fn scene(options: DebugOptions) -> DebugScene {
        DebugScene::new(&options, PatternColor::nominal())
    }

    fn snapshot_at(scene: &mut DebugScene, out: &OutputFrame, t: Duration) -> SceneSnapshot {
        let mut snapshot = SceneSnapshot::default();
        scene.add_to(&mut snapshot, out, t);
        snapshot
    }

    fn every_option() -> DebugOptions {
        DebugOptions {
            invert: Some(area(100, 50, 300, 200)),
            invert_moving: Some(Size::new(200, 120).expect("a size")),
            hdr_pattern: true,
            gpu_delay: None,
        }
    }

    /// Without `--debug-*` flags the scene draws nothing and does not move: the frames are
    /// M1a's.
    #[test]
    fn without_flags_nothing_is_drawn() {
        let mut scene = scene(DebugOptions::default());
        let out = frame(1920, 1080, 120);

        let snapshot = snapshot_at(&mut scene, &out, ms(1234));

        assert!(snapshot.overlays.is_empty() && snapshot.cursor.is_none());
        assert!(!scene.is_animated());
        let still = DebugOptions {
            invert: Some(area(0, 0, 10, 10)),
            hdr_pattern: true,
            ..DebugOptions::default()
        };
        assert!(!self::scene(still).is_animated(), "nothing moves");
    }

    /// The moving rectangle animates the scene: S4's `split` run moves it, and it must keep
    /// moving when no client damages the output.
    #[test]
    fn the_moving_rectangle_animates_the_scene() {
        let moving = DebugOptions {
            invert_moving: Some(Size::new(200, 120).expect("a size")),
            ..DebugOptions::default()
        };
        assert!(scene(moving).is_animated(), "the moving rectangle alone");
    }

    /// The path is a pure function of the area and the time: it stays inside the area,
    /// moves at its speed (a few pixels per frame at any refresh), and comes back after one
    /// loop.
    #[test]
    fn the_scripted_path_is_a_pure_function_of_time() {
        let a = area(-1920, 100, 1920, 1080);
        let loop_time = 2.0 * (1920.0 + 1080.0) * 0.75 / PATH_SPEED;
        for t in (0..20_000).step_by(37).map(ms) {
            let p = scripted_path(a, t);
            assert_eq!(p, scripted_path(a, t), "the same at the same time");
            assert!(
                p.x() >= -1920.0 && p.x() <= 0.0 && p.y() >= 100.0 && p.y() <= 1180.0,
                "{t:?}: {p:?} inside"
            );
            let frame = ms(7);
            let moved = distance(p, scripted_path(a, t + frame));
            let along = PATH_SPEED * frame.as_secs_f64();
            assert!(
                moved <= along + 1e-9 && moved >= along / 2.0,
                "{t:?}: moved {moved} in a frame"
            );
            let later = t + Duration::from_secs_f64(loop_time);
            assert!(
                distance(p, scripted_path(a, later)) < 1e-6,
                "{t:?}: one loop"
            );
        }
        assert_eq!(
            scripted_path(a, ms(0)),
            Point::new(-1680.0, 235.0),
            "from its corner"
        );
    }

    /// The moving rectangle follows the scripted path: its center is on it, whatever the
    /// scene drew before (a pure function of the time), and the still rectangle and the
    /// pattern stay where they are; the scene draws no cursor.
    #[test]
    fn the_moving_parts_follow_the_path() {
        let out = frame(2400, 1350, 180);
        let a = out.logical_rect();
        let mut forwards = scene(every_option());
        let mut backwards = scene(every_option());
        let times: Vec<Duration> = (0..40).map(|i| ms(i * 113)).collect();
        let first: Vec<SceneSnapshot> = times
            .iter()
            .map(|&t| snapshot_at(&mut forwards, &out, t))
            .collect();
        let second: Vec<SceneSnapshot> = times
            .iter()
            .rev()
            .map(|&t| snapshot_at(&mut backwards, &out, t))
            .collect();

        for (i, (&t, snapshot)) in times.iter().zip(&first).enumerate() {
            let p = scripted_path(a, t);
            assert!(snapshot.cursor.is_none(), "{t:?}: no cursor");

            let SceneOverlay::Backdrop(moving) = &snapshot.overlays[0] else {
                panic!(
                    "the moving rectangle comes first: {:?}",
                    snapshot.overlays[0]
                );
            };
            assert_eq!(moving.effect, BackdropEffect::Invert);
            let r = moving.rect;
            let center = Point::new(r.left() + r.width() / 2.0, r.top() + r.height() / 2.0);
            assert!(distance(center, p) < 1e-9, "{t:?}");
            assert!(
                (r.width() - 200.0).abs() < 1e-9 && (r.height() - 120.0).abs() < 1e-9,
                "{r:?}"
            );

            let SceneOverlay::Backdrop(still) = &snapshot.overlays[1] else {
                panic!("then the still one: {:?}", snapshot.overlays[1]);
            };
            assert_eq!(
                (
                    still.rect.left(),
                    still.rect.top(),
                    still.rect.width(),
                    still.rect.height()
                ),
                (100.0, 50.0, 300.0, 200.0)
            );
            assert!(snapshot.overlays.len() > 20, "and the pattern");

            let other = &second[times.len() - 1 - i];
            assert_eq!(other.overlays.len(), snapshot.overlays.len());
            let SceneOverlay::Backdrop(other_moving) = &other.overlays[0] else {
                panic!("the moving rectangle comes first: {:?}", other.overlays[0]);
            };
            assert_eq!(other_moving.rect, moving.rect, "{t:?}");
        }
        assert!(forwards.is_animated());
    }

    /// The overlays keep their keys from frame to frame (so their elements do), and no two
    /// share one.
    #[test]
    fn overlays_keep_their_keys() {
        let out = frame(1920, 1080, 120);
        let mut scene = scene(every_option());
        let keys = |s: &SceneSnapshot| -> Vec<u64> {
            let mut keys: Vec<u64> = s
                .overlays
                .iter()
                .map(|o| match o {
                    SceneOverlay::Image(i) => i.key.0,
                    SceneOverlay::Solid(s) => s.key.0,
                    SceneOverlay::Backdrop(b) => b.key.0,
                })
                .collect();
            keys.sort_unstable();
            keys
        };
        let a = keys(&snapshot_at(&mut scene, &out, ms(0)));
        let b = keys(&snapshot_at(&mut scene, &out, ms(500)));
        assert_eq!(a, b);
        let mut unique = a.clone();
        unique.dedup();
        assert_eq!(unique, a, "distinct keys");
    }
}
