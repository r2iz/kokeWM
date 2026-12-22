// SPDX-License-Identifier: GPL-3.0-or-later
//! How a button's colors move when the pointer comes, goes or presses. Colors only: what is
//! hit, what an answer means and when Allow is armed never depend on them.

use koke_anim::{CubicBezier, Curve};
use koke_time::MonoTime;
use koke_ui::animate::{Precision, Transition, Values};
use koke_ui::{Animation, Color};

use crate::app::agent::Decision;
use crate::wm::WindowId;

/// A duration and the control points of a CSS `cubic-bezier`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Ease {
    pub(super) ms: u16,
    pub(super) bezier: [f64; 4],
}

impl Ease {
    pub(super) fn animation(&self) -> Animation {
        let [x1, y1, x2, y2] = self.bezier;
        match CubicBezier::new(x1, y1, x2, y2) {
            Ok(curve) => Animation::Timed {
                duration_ms: self.ms.into(),
                curve: Some(Curve::CubicBezier(curve)),
            },
            Err(_) => Animation::None,
        }
    }
}

/// The declared motion of every button.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ButtonMotion {
    pub(super) enter: Ease,
    pub(super) leave: Ease,
    pub(super) press: Ease,
    pub(super) release: Ease,
}

impl ButtonMotion {
    /// `None`: at once. Whether Allow can be pressed is never shown late.
    fn between(&self, from: ButtonState, to: ButtonState) -> Option<&Ease> {
        use ButtonState::{Asleep, Hovered, Pressed, Rest};
        match (from, to) {
            (Asleep, _) | (_, Asleep) => None,
            _ if from == to => None,
            (_, Pressed) => Some(&self.press),
            (Pressed, _) => Some(&self.release),
            (_, Hovered) => Some(&self.enter),
            (_, Rest) => Some(&self.leave),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SurfaceKey {
    /// The cards at the top of the output.
    Main,
    Badge(WindowId),
}

/// A button, whatever its place in the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ButtonKey {
    pub(super) surface: SurfaceKey,
    pub(super) decision: Decision,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ButtonState {
    /// Allow, before it is armed.
    Asleep,
    Rest,
    Hovered,
    Pressed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ButtonPaint {
    pub(super) fill: Color,
    pub(super) edge: Color,
}

/// A button's state and its declared colors in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ButtonLook {
    pub(super) key: ButtonKey,
    pub(super) state: ButtonState,
    pub(super) paint: ButtonPaint,
}

/// The colors of the buttons that move at some time; the others have their declared ones.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct ButtonPaints(Vec<(ButtonKey, ButtonPaint)>);

impl ButtonPaints {
    pub(super) fn get(&self, key: ButtonKey) -> Option<ButtonPaint> {
        let (_, paint) = self.0.iter().find(|(k, _)| *k == key)?;
        Some(*paint)
    }
}

#[derive(Debug, Clone)]
struct Button {
    look: ButtonLook,
    fill: Transition<Values<4>>,
    edge: Transition<Values<4>>,
}

impl Button {
    fn still(look: ButtonLook) -> Self {
        Self {
            look,
            fill: Transition::still(Values::of_color(look.paint.fill)),
            edge: Transition::still(Values::of_color(look.paint.edge)),
        }
    }

    /// On to `look` from the colors at `now`. The speed is not carried on: it could take the
    /// colors past the declared ones, where the label may not be readable.
    fn eased(&self, look: ButtonLook, ease: &Ease, now: MonoTime) -> Self {
        let animation = ease.animation();
        let toward = |from: &Transition<Values<4>>, color| {
            let (from, to) = (from.sample(now), Values::of_color(color));
            let still = Values([0.; 4]);
            Transition::new(&animation, from, still, to, now, Precision::Fraction)
        };
        Self {
            look,
            fill: toward(&self.fill, look.paint.fill),
            edge: toward(&self.edge, look.paint.edge),
        }
    }

    fn moves(&self, t: MonoTime) -> bool {
        !(self.fill.is_done(t) && self.edge.is_done(t))
    }
}

/// The buttons of one output's panel.
#[derive(Debug, Default)]
pub(super) struct ButtonMotions {
    revision: u64,
    buttons: Vec<Button>,
}

impl ButtonMotions {
    /// The panel of `revision` now has the buttons `looks`. Only a change of a button's state
    /// moves; a new panel, a new button and other colors are there at once, as is everything
    /// without `motion`.
    pub(super) fn follow(
        &mut self,
        motion: Option<&ButtonMotion>,
        revision: u64,
        looks: Vec<ButtonLook>,
        now: MonoTime,
    ) {
        let motion = motion.filter(|_| self.revision == revision);
        let before = std::mem::take(&mut self.buttons);
        self.revision = revision;
        self.buttons = (looks.into_iter())
            .map(|look| {
                let known = motion.zip(before.iter().find(|b| b.look.key == look.key));
                let Some((motion, button)) = known else {
                    return Button::still(look);
                };
                if button.look == look {
                    return button.clone();
                }
                match motion.between(button.look.state, look.state) {
                    Some(ease) => button.eased(look, ease, now),
                    None => Button::still(look),
                }
            })
            .collect();
    }

    /// The colors in the frame shown at `target`.
    pub(super) fn paints(&self, target: MonoTime) -> ButtonPaints {
        let moving = self.buttons.iter().filter(|b| b.moves(target));
        ButtonPaints(
            moving
                .map(|b| {
                    let paint = ButtonPaint {
                        fill: b.fill.sample(target).color(),
                        edge: b.edge.sample(target).color(),
                    };
                    (b.look.key, paint)
                })
                .collect(),
        )
    }

    /// Whether a frame shown at `t` is not the last of a change.
    pub(super) fn moves(&self, t: MonoTime) -> bool {
        self.buttons.iter().any(|b| b.moves(t))
    }
}

#[cfg(test)]
mod tests;
