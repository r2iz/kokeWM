// SPDX-License-Identifier: GPL-3.0-or-later
//! The look of one window on one output's frame ([`VisualState`]), and the values a
//! transition moves through ([`Look`]).

use crate::wm::turn::{Tilt, WindowTurn};
use koke_anim::{VectorSpace, WobblyMesh};
use koke_geom::{Affine2, GlobalLogical, Homography, Point, Rect, Size};

use super::crossfade;
use super::declared::LookChannel;
use super::transition::{EffectKind, EffectParams, TransitionSpec};

/// The size Wayfire's zoom grows a window from when the transition does not say (推論:
/// Wayfire's `zoom_animation` starts at a third; E1 and S8 confirm it).
const ZOOM_FROM: f64 = 1.0 / 3.0;

/// How high the line a zap folds a window into is, and how wide the dot the line shrinks to,
/// in logical pixels (推論 from Wayfire's zap as seen: J-1111; S8 confirms it).
const ZAP_LINE: f64 = 2.0;

/// How one window looks on one output's frame (ADR-027 decision 2). The identity
/// ([`VisualState::is_identity`]) is drawn as the window's plain surfaces.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct VisualState {
    /// The window's frame where the window manager has it.
    pub(crate) rest: Rect<f64, GlobalLogical>,
    /// Where the frame is drawn: `rest` itself, or scaled about its middle.
    pub(crate) drawn: Rect<f64, GlobalLogical>,
    /// In [0, 1].
    pub(crate) alpha: f64,
    /// The part of `alpha` an open overview mode gives the window in place (`fx::InPlace`;
    /// K6 of judgment-log 142), in [0, 1]: its popups are drawn at it alone (none at 0).
    pub(crate) in_place: f64,
    /// The wobbly mesh the frame is drawn on, while it wobbles.
    pub(crate) mesh: Option<WobblyMesh>,
    /// How far the frame is squeezed into a target (minimizing: squeezimize), while it is.
    pub(crate) squeeze: Option<Squeeze>,
    /// While grid's crossfade runs: how much of the new contents shows over the old ones
    /// (`fx::crossfade`), in [0, 1].
    pub(crate) crossfade: Option<f64>,
    /// How far the frame is turned about the middle of `drawn`, in radians, clockwise on the
    /// screen (wrot's: m4-plan E16); in (−π, π].
    pub(crate) rotation: f64,
    pub(crate) tilt: Tilt,
    /// The user's shader a declared effect draws the window with, while it does (m7-plan
    /// 4.7); `None`: the built-in draws.
    pub(crate) shader: Option<ShaderLook>,
}

/// A user's shader a declared effect draws a window with on one frame (m7-plan 4.7, ABI v1):
/// the shader's original key, the user values (the effect's static ones, then its case's
/// `SHADER_PARAM` outputs: freeze table 1.2), the seconds since the effect began, and what
/// binding 1 reads.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ShaderLook {
    /// The key the policy declared the shader by.
    pub(crate) key: [u8; 32],
    /// The declared effect's id, whose shader before this one may draw until this one is
    /// ready (J-7229).
    pub(crate) effect: u32,
    /// Static values first, then the animated ones.
    pub(crate) values: Vec<f32>,
    /// Seconds since the effect began.
    pub(crate) time: f32,
    /// What binding 1 reads; `None`: nothing.
    pub(crate) second: Option<ShaderSecond>,
    /// How the app draws it on this frame (fx leaves it `None`; `None`: the effect's look is
    /// drawn without the shader this frame, A11 (b)).
    pub(crate) drawn: Option<ShaderDrawn>,
}

/// How the app resolved a window's shader for one frame (m7-plan 4.7): the pipeline the frame
/// looks up (the look is drawn without the shader while the pipeline is not in the frames'
/// lookup) and the user values as ABI v1 packs them.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct ShaderDrawn {
    pub(crate) pipeline: koke_render::UserDrawKey,
    pub(crate) values: koke_render::ops::UserValues,
}

/// What a declared effect's shader reads at binding 1 (`EffectSecond`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ShaderSecond {
    /// The window's old content.
    Old,
    /// The copy of what is behind the window.
    Backdrop,
}

/// A window's frame squeezed into a rectangle (Wayfire's squeezimize; m4-plan E3).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Squeeze {
    /// Where the frame squeezes into.
    pub(crate) into: Rect<f64, GlobalLogical>,
    /// How far: 0 is the frame as it is, 1 all of it in `into`.
    pub(crate) t: f64,
}

impl VisualState {
    /// The window as it is: its frame at `rest`, opaque, flat.
    pub(crate) fn identity(rest: Rect<f64, GlobalLogical>) -> Self {
        Self {
            rest,
            drawn: rest,
            alpha: 1.0,
            in_place: 1.0,
            mesh: None,
            squeeze: None,
            crossfade: None,
            rotation: 0.0,
            tilt: Tilt::default(),
            shader: None,
        }
    }

    /// Whether the window looks exactly as it is: no effect to draw.
    pub(crate) fn is_identity(&self) -> bool {
        self.drawn == self.rest
            && self.alpha == 1.0
            && self.in_place == 1.0
            && self.crossfade.is_none()
            && self.is_upright()
    }

    /// Whether the window is moved, scaled and faded at most: on no mesh, neither turned nor
    /// tilted, drawn by no user's shader.
    pub(crate) fn is_upright(&self) -> bool {
        self.mesh.is_none()
            && self.squeeze.is_none()
            && self.rotation == 0.0
            && self.tilt.is_flat()
            && self.shader.is_none()
    }

    /// Where the frame is drawn, as a map of the plane from where it rests: scaled about its
    /// middle to `drawn`'s size, moved to `drawn`'s middle, and turned by `rotation` about
    /// it. Meshes use this affine placement alone.
    pub(crate) fn placement(&self) -> Affine2<GlobalLogical> {
        self.placed(self.rotation)
    }

    /// The plane shared by the client, decoration and damage bounds.
    pub(crate) fn projection(&self) -> Homography<GlobalLogical, GlobalLogical> {
        if self.tilt.is_flat() {
            return self.placement().homography();
        }
        let turn = WindowTurn {
            rotation: self.rotation,
            tilt: self.tilt,
        };
        self.placed(0.0)
            .homography()
            .then(&turn.projection(self.drawn))
    }

    /// The look of a window that is itself turned by `turn` (wrot: ADR-027 decision 4) while an
    /// effect draws it as `self` does: where the effect puts its frame, turned about the middle
    /// of that, the effect's own rotation added in the plane.
    pub(super) fn turned_by(mut self, turn: WindowTurn) -> Self {
        self.rotation = added(self.rotation, turn.rotation);
        self.tilt = turn.tilt;
        // The mesh renderer is affine. Keep the tilted plane intact as it minimizes.
        if !self.tilt.is_flat()
            && let Some(squeeze) = self.squeeze.take()
        {
            self.drawn = crossfade::between(self.drawn, squeeze.into, squeeze.t);
        }
        self
    }

    fn placed(&self, rotation: f64) -> Affine2<GlobalLogical> {
        let middle = |r: Rect<f64, GlobalLogical>| {
            Point::<f64, GlobalLogical>::new(r.left() + r.width() / 2.0, r.top() + r.height() / 2.0)
        };
        let ratio = |to: f64, from: f64| if from > 0.0 { to / from } else { 1.0 };
        let (rest, drawn) = (self.rest, self.drawn);
        let (from, to) = (middle(rest), middle(drawn));
        Affine2::scaling(
            ratio(drawn.width(), rest.width()),
            ratio(drawn.height(), rest.height()),
        )
        .about(from)
        .then(&Affine2::translation(to.x() - from.x(), to.y() - from.y()))
        .then(&Affine2::rotation(rotation).about(to))
    }
}

/// A declared effect's rotation `effect` added to a window's own `own`, kept in (−π, π] (the
/// own one alone as it is).
fn added(effect: f64, own: f64) -> f64 {
    if effect == 0.0 {
        return own;
    }
    let sum = effect + own;
    let (pi, tau) = (std::f64::consts::PI, std::f64::consts::TAU);
    if sum > -pi && sum <= pi {
        return sum;
    }
    let kept = sum - (sum / tau).round() * tau;
    if kept <= -pi { kept + tau } else { kept }
}

/// The values a window's transition moves through: the frame's size relative to its rest
/// (about its middle), its alpha, how far a zap folded it (0: not at all, 1: to a dot), and
/// how far it is squeezed into its target.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(super) struct Look {
    scale: f64,
    alpha: f64,
    /// How far the frame is squeezed into its target (squeezimize): 0 not at all.
    squeeze: f64,
    zap: f64,
}

impl Look {
    /// The window as it is.
    pub(super) const IDENTITY: Self = Self {
        scale: 1.0,
        alpha: 1.0,
        squeeze: 0.0,
        zap: 0.0,
    };

    /// The window hidden at once, before a change after it: not seen.
    pub(super) const UNSEEN: Self = Self {
        scale: 1.0,
        alpha: 0.0,
        squeeze: 0.0,
        zap: 0.0,
    };

    /// How the window looks hidden by `spec`'s effect: where showing starts and hiding ends.
    /// A squeezimize with its target squeezes the window into it, opaque (m4-plan E3); a zap
    /// folds the window to a dot (E2). The effects drawn otherwise than by a window's look
    /// (slide, crossfade: E8, E11), and a squeezimize the app gave no target, fade here.
    pub(super) fn hidden(spec: &TransitionSpec) -> Self {
        if spec.squeeze_target().is_some() {
            return Self {
                scale: 1.0,
                alpha: 1.0,
                squeeze: 1.0,
                zap: 0.0,
            };
        }
        let (scale, zap) = match (spec.effect, spec.params) {
            (EffectKind::Zoom, Some(EffectParams::Zoom { from_scale })) => (from_scale, 0.0),
            (EffectKind::Zoom, _) => (ZOOM_FROM, 0.0),
            (EffectKind::Zap, _) => (1.0, 1.0),
            _ => (1.0, 0.0),
        };
        Self {
            scale,
            alpha: 0.0,
            squeeze: 0.0,
            zap,
        }
    }

    /// The look of each channel's value.
    pub(super) fn of_channels(value: impl Fn(LookChannel) -> f64) -> Self {
        Self {
            scale: value(LookChannel::Scale),
            alpha: value(LookChannel::Alpha),
            squeeze: value(LookChannel::Squeeze),
            zap: value(LookChannel::Zap),
        }
    }

    /// Its value of `channel`.
    pub(super) fn channel(self, channel: LookChannel) -> f64 {
        match channel {
            LookChannel::Scale => self.scale,
            LookChannel::Alpha => self.alpha,
            LookChannel::Squeeze => self.squeeze,
            LookChannel::Zap => self.zap,
        }
    }

    /// The window as it is, at `alpha`.
    pub(super) fn faded(alpha: f64) -> Self {
        Self {
            alpha,
            ..Self::IDENTITY
        }
    }

    /// Whether the values are finite (a velocity at a curve's vertical start is not).
    pub(super) fn is_finite(self) -> bool {
        self.scale.is_finite()
            && self.alpha.is_finite()
            && self.squeeze.is_finite()
            && self.zap.is_finite()
    }

    /// The window's look on a frame when its frame rests at `rest`, squeezed `into` that if
    /// its look squeezes it.
    pub(super) fn visual(
        self,
        rest: Rect<f64, GlobalLogical>,
        into: Option<Rect<f64, GlobalLogical>>,
    ) -> VisualState {
        let alpha = self.alpha.clamp(0.0, 1.0);
        let scale = self.scale.max(0.0);
        let (zx, zy) = zap_scales(self.zap, rest);
        let (sx, sy) = (scale * zx, scale * zy);
        let drawn = if sx == 1.0 && sy == 1.0 {
            rest
        } else {
            scaled_about_middle(rest, sx, sy)
        };
        let squeeze = into.filter(|_| self.squeeze != 0.0).map(|into| Squeeze {
            into,
            t: self.squeeze.clamp(0.0, 1.0),
        });
        VisualState {
            rest,
            drawn,
            alpha,
            in_place: 1.0,
            mesh: None,
            squeeze,
            crossfade: None,
            rotation: 0.0,
            tilt: Tilt::default(),
            shader: None,
        }
    }
}

/// How a zap folded `zap` of the way (clamped to [0, 1]) scales a frame resting at `rest`,
/// across and down, like a screen turned off (J-1111): over the first half its height folds
/// into a line [`ZAP_LINE`] high, over the second the line's width shrinks into a dot as wide.
/// A frame no larger than the line keeps its extent.
fn zap_scales(zap: f64, rest: Rect<f64, GlobalLogical>) -> (f64, f64) {
    let zap = if zap.is_nan() {
        0.0
    } else {
        zap.clamp(0.0, 1.0)
    };
    let line = |extent: f64| {
        if extent > ZAP_LINE {
            ZAP_LINE / extent
        } else {
            1.0
        }
    };
    let (dot, flat) = (line(rest.width()), line(rest.height()));
    if zap <= 0.5 {
        (1.0, 1.0 - zap * 2.0 * (1.0 - flat))
    } else {
        (1.0 - (zap - 0.5) * 2.0 * (1.0 - dot), flat)
    }
}

/// `rect` scaled by `sx` across and `sy` down (finite, not below 0) about its middle.
fn scaled_about_middle(
    rect: Rect<f64, GlobalLogical>,
    sx: f64,
    sy: f64,
) -> Rect<f64, GlobalLogical> {
    let (w, h) = (rect.width() * sx, rect.height() * sy);
    let middle: Point<f64, GlobalLogical> = Point::new(
        rect.left() + rect.width() / 2.0,
        rect.top() + rect.height() / 2.0,
    );
    let size = Size::new(w, h).unwrap_or(rect.size());
    Rect::new(Point::new(middle.x() - w / 2.0, middle.y() - h / 2.0), size).unwrap_or(rect)
}

impl VectorSpace for Look {
    const ZERO: Self = Self {
        scale: 0.0,
        alpha: 0.0,
        squeeze: 0.0,
        zap: 0.0,
    };

    fn add(self, other: Self) -> Self {
        Self {
            scale: self.scale + other.scale,
            alpha: self.alpha + other.alpha,
            squeeze: self.squeeze + other.squeeze,
            zap: self.zap + other.zap,
        }
    }

    fn sub(self, other: Self) -> Self {
        Self {
            scale: self.scale - other.scale,
            alpha: self.alpha - other.alpha,
            squeeze: self.squeeze - other.squeeze,
            zap: self.zap - other.zap,
        }
    }

    fn scale(self, k: f64) -> Self {
        Self {
            scale: self.scale * k,
            alpha: self.alpha * k,
            squeeze: self.squeeze * k,
            zap: self.zap * k,
        }
    }

    fn length(self) -> f64 {
        self.scale
            .hypot(self.alpha)
            .hypot(self.squeeze)
            .hypot(self.zap)
    }
}

#[cfg(test)]
mod ir_join;
