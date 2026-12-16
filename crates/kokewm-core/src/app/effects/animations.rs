// SPDX-License-Identifier: GPL-3.0-or-later
//! config.toml's `[animations]` in fx's terms (m4-plan 4.1's `app::effects`, 4.6's last
//! column): the transitions of the changes no rule of the policy animates, the overlay
//! panels' fade and the start's.

use koke_anim::Curve;

use crate::config::{AnimationEffect, AnimationsConfig, Easing, Timing, WindowAnimation};
use crate::fx::{
    EffectKind, EffectParams, TransitionChoice, TransitionDefaults, TransitionSpec, Trigger,
};

/// The gap of a group switch's slide (Wayfire's vswitch `gap`).
const SLIDE_GAP_PX: u32 = 20;

/// The configured transitions of the windows' changes.
pub(crate) fn transition_defaults(config: &AnimationsConfig) -> TransitionDefaults {
    let mut defaults = TransitionDefaults::AT_ONCE;
    for (trigger, animation) in [
        (Trigger::Open, &config.open),
        (Trigger::Close, &config.close),
        (Trigger::Minimize, &config.minimize),
        (Trigger::GroupSwitch, &config.group_switch),
    ] {
        defaults.set(trigger, animation.as_ref().map(window_spec));
    }
    defaults
}

/// How a panel of the overlay layer fades as it maps (`layer_fade`).
pub(crate) fn layer_fade(config: &AnimationsConfig) -> TransitionChoice {
    config
        .layer_fade
        .map_or(TransitionChoice::AtOnce, |timing| {
            TransitionChoice::Animate(fade(timing))
        })
}

/// How the outputs fade in from black at the start (`startup`).
pub(crate) fn startup(config: &AnimationsConfig) -> Option<TransitionSpec> {
    config.startup.map(fade)
}

fn window_spec(animation: &WindowAnimation) -> TransitionSpec {
    let (effect, params) = match animation.effect {
        AnimationEffect::Fade => (EffectKind::Fade, None),
        AnimationEffect::Zoom => (EffectKind::Zoom, None),
        AnimationEffect::Zap => (EffectKind::Zap, None),
        AnimationEffect::Squeezimize => (EffectKind::Squeezimize, None),
        AnimationEffect::Slide => (
            EffectKind::Slide,
            Some(EffectParams::Slide {
                gap_px: SLIDE_GAP_PX,
            }),
        ),
    };
    TransitionSpec {
        effect,
        duration: animation.timing.duration,
        curve: curve(animation.timing.curve),
        params,
    }
}

fn fade(timing: Timing) -> TransitionSpec {
    TransitionSpec {
        effect: EffectKind::Fade,
        duration: timing.duration,
        curve: curve(timing.curve),
        params: None,
    }
}

pub(super) fn curve(easing: Easing) -> Curve {
    match easing {
        Easing::Linear => Curve::wf_linear(),
        Easing::Circle => Curve::wf_circle(),
        Easing::Sigmoid => Curve::wf_sigmoid(),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_anim::Curve;

    use super::{layer_fade, startup, transition_defaults};
    use crate::config::AnimationsConfig;
    use crate::fx::{EffectKind, TransitionChoice, TransitionDefaults};

    /// m4-plan E1–E4: the configuration's defaults are Wayfire's transitions, fade and start.
    #[test]
    fn the_default_animations_are_wayfires() {
        let config = AnimationsConfig::default();
        assert_eq!(transition_defaults(&config), TransitionDefaults::wayfire());
        let TransitionChoice::Animate(fade) = layer_fade(&config) else {
            panic!("the overlay layer fades");
        };
        assert_eq!(
            (fade.effect, fade.duration, fade.curve),
            (
                EffectKind::Fade,
                Duration::from_millis(250),
                Curve::wf_circle()
            )
        );
        let start = startup(&config).expect("the start fades");
        assert_eq!(
            (start.duration, start.curve),
            (Duration::from_millis(600), Curve::wf_linear())
        );

        let none = AnimationsConfig::AT_ONCE;
        assert_eq!(transition_defaults(&none), TransitionDefaults::AT_ONCE);
        assert_eq!(layer_fade(&none), TransitionChoice::AtOnce);
        assert_eq!(startup(&none), None);
    }
}
