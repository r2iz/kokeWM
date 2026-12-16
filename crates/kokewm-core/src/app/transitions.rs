// SPDX-License-Identifier: GPL-3.0-or-later
//! How each change kokeWM makes is to be animated, as the rules of transitions chose it
//! (m4-stage2-freeze 7.3, ADR-022 decisions 8, 9): the policy's command or rule, else
//! kokeWM's configuration, else at once. The choices wait here, by what they animate, for the
//! effects to take them (`fx`, ADR-027) when the change happens; the latest choice for the
//! same change wins. In kokeWM's own terms: the policy contract is converted in
//! `app::policy::bridge`.

use std::collections::BTreeMap;
use std::time::Duration;

use koke_anim::{CubicBezier, Curve, Lut, Spring, SpringParams};
use koke_geom::{GlobalLogical, Rect};
use koke_time::MonoTime;

use crate::fx::{EffectKind, EffectParams, Said, TransitionSpec};
use crate::input::OutputId;
use crate::wm::WindowId;

/// A built-in effect, with its own parameters (`None`: kokeWM's configuration's).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum AnimationEffect {
    Fade,
    /// Wayfire's zoom, from this part of the window's size.
    Zoom {
        from_scale: Option<f64>,
    },
    /// Wayfire's zap.
    Zap,
    /// Wayfire's squeezimize, into this rectangle (`None`: the bottom middle of the
    /// window's output).
    Squeezimize {
        target: Option<Rect<f64, GlobalLogical>>,
    },
    /// A group switch that slides, this many logical pixels between the groups.
    Slide {
        gap: Option<u32>,
    },
    /// The old and the new contents cross-fade.
    Crossfade,
}

/// How an animation's progress goes with its time.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum AnimationCurve {
    Linear,
    Spring {
        stiffness: f64,
        damping: f64,
        mass: f64,
    },
    Bezier {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
    },
    /// The progress at evenly spaced times from start to end.
    Lut(Vec<f32>),
}

/// An animation the policy declared.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Animation {
    pub(crate) effect: AnimationEffect,
    /// For a spring, the longest it may take.
    pub(crate) duration: Duration,
    pub(crate) curve: AnimationCurve,
}

/// How a change is animated.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum TransitionChoice {
    /// At once: the policy said so.
    AtOnce,
    /// As kokeWM's configuration says (`[animations]`): the policy said nothing.
    Configured,
    /// As the policy declared.
    Declared(Animation),
    /// As the policy's declared effect (version 4's `user_effect`), and as the same command
    /// or rule says without it (its `effect`): what runs when fx has no such effect.
    UserEffect {
        effect: u32,
        otherwise: Box<TransitionChoice>,
        /// The command's or rule's own duration and curve where its `effect` leaves them to
        /// kokeWM's configuration (`Unspecified`): the declared effect's timing before
        /// config.toml's (m7-plan 4.4; J-6172).
        timing: Option<RuleTiming>,
    },
}

/// A command's or rule's duration and curve, without an effect of its own.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RuleTiming {
    pub(crate) duration: Duration,
    pub(crate) curve: AnimationCurve,
}

impl TransitionChoice {
    /// What the choice says in fx's terms (the first column of the rules of transitions
    /// that says something decides: `fx::TransitionChoice::choose`): nothing when the
    /// configuration is to decide.
    pub(crate) fn said(self) -> Said {
        match self {
            Self::AtOnce => Said::AtOnce,
            Self::Configured => Said::Nothing,
            Self::Declared(animation) => Said::Animate(animation.spec()),
            Self::UserEffect {
                effect,
                otherwise,
                timing,
            } => Said::Declared {
                effect,
                otherwise: Box::new(otherwise.said()),
                timing: timing.map(|t| (t.duration, t.curve.curve(t.duration))),
            },
        }
    }
}

impl Animation {
    /// The animation as fx draws it.
    fn spec(self) -> TransitionSpec {
        let (effect, params) = match self.effect {
            AnimationEffect::Fade => (EffectKind::Fade, None),
            AnimationEffect::Zoom { from_scale } => (
                EffectKind::Zoom,
                from_scale.map(|from_scale| EffectParams::Zoom { from_scale }),
            ),
            AnimationEffect::Zap => (EffectKind::Zap, None),
            AnimationEffect::Squeezimize { target } => (
                EffectKind::Squeezimize,
                target.map(|target| EffectParams::Squeezimize {
                    target: Some(target),
                }),
            ),
            AnimationEffect::Slide { gap } => (
                EffectKind::Slide,
                gap.map(|gap_px| EffectParams::Slide { gap_px }),
            ),
            AnimationEffect::Crossfade => (EffectKind::Crossfade, None),
        };
        TransitionSpec {
            effect,
            duration: self.duration,
            curve: self.curve.curve(self.duration),
            params,
        }
    }
}

impl AnimationCurve {
    /// The easing over `duration`: a spring as the table of its motion from 0 to 1 (ending
    /// at 1), a curve fx cannot take as linear (the policy's contract checked it before).
    fn curve(self, duration: Duration) -> Curve {
        match self {
            Self::Linear => Curve::Linear,
            Self::Bezier { x1, y1, x2, y2 } => {
                CubicBezier::new(x1, y1, x2, y2).map_or(Curve::Linear, Curve::CubicBezier)
            }
            Self::Lut(values) => {
                let values: Vec<f64> = values.into_iter().map(f64::from).collect();
                Lut::new(&values).map_or(Curve::Linear, Curve::Lut)
            }
            Self::Spring {
                stiffness,
                damping,
                mass,
            } => SpringParams::new(stiffness, damping, mass)
                .ok()
                .and_then(|params| spring_table(params, duration))
                .map_or(Curve::Linear, Curve::Lut),
        }
    }
}

/// The motion of a spring from 0 to 1 over `duration`, at [`Lut::MAX_POINTS`] even times,
/// its last point 1.
fn spring_table(params: SpringParams, duration: Duration) -> Option<Lut> {
    let start = MonoTime::from_since_origin(Duration::ZERO);
    let spring = Spring::new(params, 0.0, 1.0, 0.0, start);
    let n = Lut::MAX_POINTS;
    let values: Vec<f64> = (0..n)
        .map(|i| {
            if i + 1 == n {
                return 1.0;
            }
            let at = duration.mul_f64(i as f64 / (n - 1) as f64);
            start.checked_add(at).map_or(1.0, |t| spring.sample(t))
        })
        .collect();
    Lut::new(&values).ok()
}

/// What a transition animates.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum TransitionTarget {
    /// The window opens.
    Open(WindowId),
    /// The window's size state or place changes (a snap's too).
    Resize(WindowId),
    /// The window is minimized or restored.
    Minimize(WindowId),
    /// The output switches its group.
    GroupSwitch(OutputId),
}

/// The choices that wait for their changes: see the module documentation.
#[derive(Debug, Default)]
pub(crate) struct Transitions {
    chosen: BTreeMap<TransitionTarget, TransitionChoice>,
    /// What [`Self::take`] took, oldest first: what the changes were animated as.
    #[cfg(test)]
    taken: Vec<(TransitionTarget, TransitionChoice)>,
}

impl Transitions {
    /// `target`'s next change is animated as `choice`.
    pub(crate) fn choose(&mut self, target: TransitionTarget, choice: TransitionChoice) {
        self.chosen.insert(target, choice);
    }

    /// What was chosen for `target`'s change (it happens now), taken: `None` if nothing
    /// was (the change is not the policy's command).
    pub(crate) fn take(&mut self, target: TransitionTarget) -> Option<TransitionChoice> {
        let chosen = self.chosen.remove(&target);
        #[cfg(test)]
        if let Some(choice) = &chosen {
            self.taken.push((target, choice.clone()));
        }
        chosen
    }

    /// Window `id` went: what waited for its changes goes too.
    pub(crate) fn forget(&mut self, id: WindowId) {
        self.chosen.retain(|target, _| match *target {
            TransitionTarget::Open(w)
            | TransitionTarget::Resize(w)
            | TransitionTarget::Minimize(w) => w != id,
            TransitionTarget::GroupSwitch(_) => true,
        });
    }

    /// What the changes took so far ([`Self::take`]), oldest first.
    #[cfg(test)]
    pub(crate) fn taken(&self) -> &[(TransitionTarget, TransitionChoice)] {
        &self.taken
    }

    /// What was chosen for `target`, without taking it.
    #[cfg(test)]
    pub(crate) fn peek(&self, target: TransitionTarget) -> Option<&TransitionChoice> {
        self.chosen.get(&target)
    }
}

#[cfg(test)]
mod tests {
    use super::{TransitionChoice, TransitionTarget, Transitions};
    use crate::input::OutputId;
    use crate::wm::{WindowId, WindowRegistry};

    fn ids() -> (WindowId, WindowId) {
        let mut registry = WindowRegistry::new();
        (registry.insert(()), registry.insert(()))
    }

    #[test]
    fn the_latest_choice_of_a_change_wins_and_is_taken_once() {
        let (a, b) = ids();
        let mut transitions = Transitions::default();
        transitions.choose(TransitionTarget::Resize(a), TransitionChoice::AtOnce);
        transitions.choose(TransitionTarget::Resize(a), TransitionChoice::Configured);
        transitions.choose(TransitionTarget::Open(b), TransitionChoice::AtOnce);
        transitions.choose(
            TransitionTarget::GroupSwitch(OutputId(1)),
            TransitionChoice::AtOnce,
        );
        assert_eq!(
            transitions.take(TransitionTarget::Resize(a)),
            Some(TransitionChoice::Configured)
        );
        assert_eq!(
            transitions.take(TransitionTarget::Resize(a)),
            None,
            "nothing chosen"
        );
        transitions.forget(b);
        assert_eq!(transitions.peek(TransitionTarget::Open(b)), None);
        assert_eq!(
            transitions.peek(TransitionTarget::GroupSwitch(OutputId(1))),
            Some(&TransitionChoice::AtOnce)
        );
    }
}
