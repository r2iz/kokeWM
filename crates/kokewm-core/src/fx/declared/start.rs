// SPDX-License-Identifier: GPL-3.0-or-later
//! What a declared effect starts from (m7-plan 4.4's start symbols and start context): the
//! app gathers it once, when the effect starts, and fx resolves each start symbol from it.

use std::collections::BTreeSet;
use std::time::Duration;

use koke_anim::Curve;
use koke_geom::{GlobalLogical, Point, Rect, Size};

use super::program::{Atom, Kind};

/// The values a start program may read (the contract's start symbols).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum StartSymbol {
    RestLeft,
    RestTop,
    RestRight,
    RestBottom,
    OutputLeft,
    OutputTop,
    OutputRight,
    OutputBottom,
    OriginX,
    OriginY,
    OriginVelocityX,
    OriginVelocityY,
    PointerX,
    PointerY,
    TargetLeft,
    TargetTop,
    TargetRight,
    TargetBottom,
    SwitchDx,
    SwitchDy,
    Scale,
    Showing,
    Duration,
    ZoomFrom,
    SlideGap,
    OldLeft,
    OldTop,
    OldRight,
    OldBottom,
}

/// Where a window was launched from: the press that asked for it, and the pointer's
/// velocity then (E3's facts).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Origin {
    pub(crate) at: Point<f64, GlobalLogical>,
    /// Logical px a second, across and down.
    pub(crate) velocity: [f64; 2],
}

/// The discrete facts of the window an effect's atoms read.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Facts {
    pub(crate) maximized: bool,
    pub(crate) fullscreen: bool,
    pub(crate) dialog: bool,
}

/// The trigger's resolved duration, curve and params (the rule's `AnimationSpec`, else
/// config.toml's): what `FromTrigger` motions and the start symbols `DURATION`, `ZOOM_FROM`
/// and `SLIDE_GAP` read.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Timing {
    pub(crate) duration: Duration,
    pub(crate) curve: Curve,
    /// Zoom's size it grows from, if the rule says.
    pub(crate) zoom_from: Option<f64>,
    /// Slide's gap, logical px, if the rule says.
    pub(crate) slide_gap: Option<f64>,
}

/// Everything a declared effect's start reads, gathered by the app when it starts (the
/// seam: E3 gives the origin, the app the rest).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StartContext {
    /// The trigger: the kind of the declaration's `kinds` that runs.
    pub(crate) kind: Kind,
    /// Toward shown (open, restore, a state's new look) or hidden (close, minimize).
    pub(crate) showing: bool,
    /// The window's rest rectangle.
    pub(crate) rest: Rect<f64, GlobalLogical>,
    /// Its output's logical rectangle.
    pub(crate) output: Rect<f64, GlobalLogical>,
    /// The output's scale.
    pub(crate) scale: f64,
    /// Where it was launched from; `None`: the hint's middle, else the window's middle,
    /// still (J-5125's (8)).
    pub(crate) origin: Option<Origin>,
    pub(crate) pointer: Point<f64, GlobalLogical>,
    /// Where a minimize goes when the rule or the app hints it (a taskbar's rectangle,
    /// `set_rectangle`): `HAS_TARGET`; the targets fall back to the output's bottom middle.
    pub(crate) target_hint: Option<Rect<f64, GlobalLogical>>,
    /// A group switch's step: cells times the output's size plus the gap, logical px.
    pub(crate) switch: [f64; 2],
    /// The rest rectangle before a state change; `None`: the rest one.
    pub(crate) old: Option<Rect<f64, GlobalLogical>>,
    /// Where a group switch's view starts when it goes on from a slide under way (fx's wall:
    /// `Fx::start_declared`), logical px: the windows may be drawn that far from their wall.
    pub(crate) view_from: Option<[f64; 2]>,
    pub(crate) facts: Facts,
    /// `None`: the declaration's own motions.
    pub(crate) timing: Option<Timing>,
    /// The declared effects (by id; the one that starts and its fallback) whose user shader
    /// cannot draw at this start (A11): fx runs the fallback instead, or the change at once.
    pub(crate) shaders_off: BTreeSet<u32>,
}

/// The size Wayfire's zoom grows a window from when nothing says (`fx::look`'s).
const ZOOM_FROM: f64 = 1.0 / 3.0;
/// The gap of a slide when nothing says (`app::effects::animations`'s).
const SLIDE_GAP: f64 = 20.0;

impl StartContext {
    /// A context of `kind` for a window resting at `rest` on an output at `output` (scale
    /// 1), toward shown if `showing`, with the pointer at the window's middle and nothing
    /// else known.
    pub(crate) fn new(
        kind: Kind,
        showing: bool,
        rest: Rect<f64, GlobalLogical>,
        output: Rect<f64, GlobalLogical>,
    ) -> Self {
        Self {
            kind,
            showing,
            rest,
            output,
            scale: 1.0,
            origin: None,
            pointer: middle(rest),
            target_hint: None,
            switch: [0.0, 0.0],
            old: None,
            view_from: None,
            facts: Facts::default(),
            timing: None,
            shaders_off: BTreeSet::new(),
        }
    }

    /// Where a minimize goes: the hint, else the output's bottom middle (a point).
    pub(crate) fn target(&self) -> Rect<f64, GlobalLogical> {
        self.target_hint.unwrap_or_else(|| {
            let at = Point::new(
                self.output.left() + self.output.width() / 2.0,
                self.output.bottom(),
            );
            Rect::new(at, Size::new(0.0, 0.0).expect("an empty size")).unwrap_or(self.rest)
        })
    }

    /// Whether `atom` holds.
    pub(crate) fn holds(&self, atom: Atom) -> bool {
        match atom {
            Atom::HasTarget => self.target_hint.is_some(),
            Atom::Maximized => self.facts.maximized,
            Atom::Fullscreen => self.facts.fullscreen,
            Atom::Dialog => self.facts.dialog,
        }
    }

    /// The launch origin and its velocity.
    fn origin(&self) -> Origin {
        self.origin.unwrap_or_else(|| Origin {
            at: middle(self.target_hint.unwrap_or(self.rest)),
            velocity: [0.0, 0.0],
        })
    }

    /// `symbol`'s value.
    pub(crate) fn read(&self, symbol: StartSymbol) -> f64 {
        use StartSymbol as S;
        let old = self.old.unwrap_or(self.rest);
        let target = self.target();
        match symbol {
            S::RestLeft => self.rest.left(),
            S::RestTop => self.rest.top(),
            S::RestRight => self.rest.right(),
            S::RestBottom => self.rest.bottom(),
            S::OutputLeft => self.output.left(),
            S::OutputTop => self.output.top(),
            S::OutputRight => self.output.right(),
            S::OutputBottom => self.output.bottom(),
            S::OriginX => self.origin().at.x(),
            S::OriginY => self.origin().at.y(),
            S::OriginVelocityX => self.origin().velocity[0],
            S::OriginVelocityY => self.origin().velocity[1],
            S::PointerX => self.pointer.x(),
            S::PointerY => self.pointer.y(),
            S::TargetLeft => target.left(),
            S::TargetTop => target.top(),
            S::TargetRight => target.right(),
            S::TargetBottom => target.bottom(),
            S::SwitchDx => self.switch[0],
            S::SwitchDy => self.switch[1],
            S::Scale => self.scale,
            S::Showing => {
                if self.showing {
                    1.0
                } else {
                    0.0
                }
            }
            S::Duration => self
                .timing
                .as_ref()
                .map_or(0.0, |timing| timing.duration.as_secs_f64()),
            S::ZoomFrom => self
                .timing
                .as_ref()
                .and_then(|timing| timing.zoom_from)
                .unwrap_or(ZOOM_FROM),
            S::SlideGap => self
                .timing
                .as_ref()
                .and_then(|timing| timing.slide_gap)
                .unwrap_or(SLIDE_GAP),
            S::OldLeft => old.left(),
            S::OldTop => old.top(),
            S::OldRight => old.right(),
            S::OldBottom => old.bottom(),
        }
    }

    /// The rectangles kokeWM holds for the effect, whose hull the drawn rectangle stays in
    /// (grown by the reach): the rest one, the origin, a minimize's or restore's target, the
    /// old one, the rest one moved by the group switch's step either way, and by where its
    /// view starts from either wall.
    pub(crate) fn hull(&self) -> Rect<f64, GlobalLogical> {
        let origin = self.origin().at;
        let moved = |[dx, dy]: [f64; 2]| {
            Rect::from_edges(
                self.rest.left() + dx,
                self.rest.top() + dy,
                self.rest.right() + dx,
                self.rest.bottom() + dy,
            )
            .unwrap_or(self.rest)
        };
        let [sx, sy] = self.switch;
        let mut rects = vec![self.rest, moved([sx, sy]), moved([-sx, -sy])];
        if let Some([vx, vy]) = self.view_from {
            rects.extend([moved([-vx, -vy]), moved([-sx - vx, -sy - vy])]);
        }
        if matches!(self.kind, Kind::Minimize | Kind::Restore) {
            rects.push(self.target());
        }
        rects.extend(self.old);
        let (mut l, mut t, mut r, mut b) = (origin.x(), origin.y(), origin.x(), origin.y());
        for rect in rects {
            l = l.min(rect.left());
            t = t.min(rect.top());
            r = r.max(rect.right());
            b = b.max(rect.bottom());
        }
        Rect::from_edges(l, t, r, b).unwrap_or(self.rest)
    }
}

/// `rect`'s middle.
fn middle(rect: Rect<f64, GlobalLogical>) -> Point<f64, GlobalLogical> {
    Point::new(
        rect.left() + rect.width() / 2.0,
        rect.top() + rect.height() / 2.0,
    )
}
