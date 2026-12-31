// SPDX-License-Identifier: GPL-3.0-or-later
//! The default package's effects standing in for kokeWM's built-in ones (m7-plan 4.2, 12 の 6;
//! ADR-032 decision 13; E4): once the built-ins are retired (`BuiltIns::Retired`), a
//! transition the rules of transitions chose a built-in effect for (config.toml's
//! `[animations]`, a rule or command of any stage) runs the default package's effect that
//! draws that built-in's look on that change, from the set the choice is made with
//! (`State::transition_declarations`); the built-in stays what the rules chose without it (an
//! effect fx cannot run, or one the gate does not admit, falls back to it).
//!
//! | The change | The built-in chosen | The default effect standing in |
//! |---|---|---|
//! | open, close, minimize, restore | zoom, zap, fade | the same |
//! | open, minimize, restore | squeezimize with a target (a taskbar's, the output's bottom middle) | squeezimize |
//! | close | squeezimize with a target | none: a ghost squeezes only as its window did when it closed |
//! | open, close, minimize, restore | squeezimize without a target (no output), slide, crossfade | fade (the built-in look fades) |
//! | a size state, a snap | crossfade | crossfade |
//! | a group switch | slide, fade | the same |
//! | anything else | — | none |

use koke_policy::contract::Effect;

use crate::app::State;
use crate::app::declared_copy::source::BuiltIns;
use crate::app::policy::declarations::effects::DeclaredEffectSet;
use crate::fx::{DeclaredChoice, EffectKind, TransitionChoice, TransitionSpec, Trigger};

/// The built-in effect whose look the default package's effect for a change of `trigger`
/// draws when the rules chose `spec` (the module's table).
pub(crate) fn stands_in(trigger: Trigger, spec: &TransitionSpec) -> Option<Effect> {
    let targeted = spec.squeeze_target().is_some();
    match (trigger, spec.effect) {
        (Trigger::State | Trigger::Snap, EffectKind::Crossfade) => Some(Effect::Crossfade),
        (Trigger::State | Trigger::Snap, _) => None,
        (Trigger::GroupSwitch, EffectKind::Slide) => Some(Effect::Slide),
        (Trigger::GroupSwitch, EffectKind::Fade) => Some(Effect::Fade),
        (Trigger::GroupSwitch, _) => None,
        (Trigger::Close, EffectKind::Squeezimize) if targeted => None,
        (_, EffectKind::Squeezimize) if targeted => Some(Effect::Squeezimize),
        (_, EffectKind::Zoom) => Some(Effect::Zoom),
        (_, EffectKind::Zap) => Some(Effect::Zap),
        (
            _,
            EffectKind::Fade | EffectKind::Squeezimize | EffectKind::Slide | EffectKind::Crossfade,
        ) => Some(Effect::Fade),
    }
}

/// The built-in effect a default effect's `stands_for` names, in fx's terms.
pub(crate) fn built_in(effect: Effect) -> Option<EffectKind> {
    match effect {
        Effect::Zoom => Some(EffectKind::Zoom),
        Effect::Zap => Some(EffectKind::Zap),
        Effect::Squeezimize => Some(EffectKind::Squeezimize),
        Effect::Fade => Some(EffectKind::Fade),
        Effect::Slide => Some(EffectKind::Slide),
        Effect::Crossfade => Some(EffectKind::Crossfade),
        _ => None,
    }
}

impl State {
    /// `choice` for a change of `trigger`, a built-in effect run by the default package's
    /// effect standing in for it (the module's table) once the built-ins are retired and the
    /// set the choice is made with holds one; else as it is.
    pub(crate) fn standing_in(
        &self,
        trigger: Trigger,
        choice: TransitionChoice,
    ) -> TransitionChoice {
        if self.policy.built_ins != BuiltIns::Retired {
            return choice;
        }
        let TransitionChoice::Animate(spec) = &choice else {
            return choice;
        };
        let Some(effect) = stands_in(trigger, spec) else {
            return choice;
        };
        let (_, set) = self.transition_declarations();
        let Some(declared) = set.standing_for(effect) else {
            return choice;
        };
        TransitionChoice::Declared(DeclaredChoice {
            effect: declared.id.0,
            timing: Some(spec.clone()),
            otherwise: Box::new(choice),
            context: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_anim::Curve;
    use koke_geom::{Point, Rect, Size};

    use super::*;
    use crate::fx::EffectParams;

    fn spec(effect: EffectKind, target: bool) -> TransitionSpec {
        let at = Rect::new(Point::new(10.0, 20.0), Size::new(0.0, 0.0).unwrap()).unwrap();
        TransitionSpec {
            effect,
            duration: Duration::from_millis(300),
            curve: Curve::Linear,
            params: (effect == EffectKind::Squeezimize).then_some(EffectParams::Squeezimize {
                target: target.then_some(at),
            }),
        }
    }

    #[test]
    fn each_built_in_choice_has_the_default_effect_that_draws_its_look() {
        use EffectKind as K;
        use Trigger as T;
        let cases = [
            (T::Open, K::Zoom, false, Some(Effect::Zoom)),
            (T::Close, K::Zap, false, Some(Effect::Zap)),
            (T::Minimize, K::Fade, false, Some(Effect::Fade)),
            (T::Minimize, K::Squeezimize, true, Some(Effect::Squeezimize)),
            (T::Open, K::Squeezimize, true, Some(Effect::Squeezimize)),
            (T::Minimize, K::Squeezimize, false, Some(Effect::Fade)),
            (T::Close, K::Squeezimize, true, None),
            (T::Close, K::Squeezimize, false, Some(Effect::Fade)),
            (T::Open, K::Slide, false, Some(Effect::Fade)),
            (T::Close, K::Crossfade, false, Some(Effect::Fade)),
            (T::State, K::Crossfade, false, Some(Effect::Crossfade)),
            (T::Snap, K::Crossfade, false, Some(Effect::Crossfade)),
            (T::State, K::Zoom, false, None),
            (T::GroupSwitch, K::Slide, false, Some(Effect::Slide)),
            (T::GroupSwitch, K::Fade, false, Some(Effect::Fade)),
            (T::GroupSwitch, K::Zoom, false, None),
        ];
        for (trigger, effect, target, want) in cases {
            assert_eq!(
                stands_in(trigger, &spec(effect, target)),
                want,
                "{trigger:?} {effect:?} {target}"
            );
        }
    }

    #[test]
    fn every_default_effect_names_a_built_in() {
        for effect in [
            Effect::Zoom,
            Effect::Zap,
            Effect::Squeezimize,
            Effect::Fade,
            Effect::Slide,
            Effect::Crossfade,
        ] {
            assert!(built_in(effect).is_some(), "{effect:?}");
        }
        assert_eq!(built_in(Effect::None), None);
    }
}
