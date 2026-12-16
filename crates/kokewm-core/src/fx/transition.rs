// SPDX-License-Identifier: GPL-3.0-or-later
//! How a change animates: the effects fx draws, the spec of one transition, and the rules
//! of transitions that choose it (m4-plan 4.6, ADR-027 decision 10).
//!
//! fx does not know the contract: `app::policy::bridge` says what the policy's command and
//! rules say ([`Said`]), and kokeWM's configuration gives the defaults
//! ([`TransitionDefaults`]).

use std::time::Duration;

use koke_anim::Curve;
use koke_geom::{GlobalLogical, Rect};

use super::declared::StartContext;

/// An effect fx draws for a transition (the contract's effects without "unspecified" and
/// "none", which are not effects but choices: [`Said`]).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum EffectKind {
    /// The window fades.
    Fade,
    /// Wayfire's zoom: the window grows from a fraction of its size as it fades in.
    Zoom,
    /// Wayfire's zap (close).
    Zap,
    /// Wayfire's squeezimize (minimize).
    Squeezimize,
    /// A group switch that slides.
    Slide,
    /// The old and the new contents cross-fade.
    Crossfade,
}

impl EffectKind {
    /// Its name, as config.toml and `kokectl` say it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Fade => "fade",
            Self::Zoom => "zoom",
            Self::Zap => "zap",
            Self::Squeezimize => "squeezimize",
            Self::Slide => "slide",
            Self::Crossfade => "crossfade",
        }
    }
}

/// An effect's own parameters (the contract's, checked).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum EffectParams {
    /// For [`EffectKind::Zoom`]: the size it grows from, in (0, 1].
    Zoom { from_scale: f64 },
    /// For [`EffectKind::Slide`]: logical pixels between the groups.
    Slide { gap_px: u32 },
    /// For [`EffectKind::Squeezimize`]: where the window squeezes into; `None`: the bottom
    /// middle of its output.
    Squeezimize {
        target: Option<Rect<f64, GlobalLogical>>,
    },
}

/// How one transition animates.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TransitionSpec {
    pub(crate) effect: EffectKind,
    /// 0: at its end at once.
    pub(crate) duration: Duration,
    pub(crate) curve: Curve,
    /// `None`: the effect's defaults.
    pub(crate) params: Option<EffectParams>,
}

impl TransitionSpec {
    /// Where a squeezimize squeezes the window into, if it is one that says so.
    pub(crate) fn squeeze_target(&self) -> Option<Rect<f64, GlobalLogical>> {
        match (self.effect, self.params) {
            (EffectKind::Squeezimize, Some(EffectParams::Squeezimize { target })) => target,
            _ => None,
        }
    }
}

/// What one source of the rules of transitions (a command's transition, the policy's rules)
/// says about a change.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Said {
    /// Nothing (absent, unspecified, or refused): the next source decides.
    Nothing,
    /// An explicit none: at once, whatever the next sources say.
    AtOnce,
    /// This transition.
    Animate(TransitionSpec),
    /// A declared effect (version 4's `user_effect`), and what the same source says without
    /// it (its `effect`): what runs when fx has no such effect. `timing`: the source's own
    /// duration and curve where its `effect` says nothing (J-6172).
    Declared {
        effect: u32,
        otherwise: Box<Said>,
        timing: Option<(Duration, Curve)>,
    },
}

/// How a change goes, as the rules of transitions chose.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum TransitionChoice {
    /// At once: the change shows at its end state.
    AtOnce,
    /// Animated so.
    Animate(TransitionSpec),
    /// As a declared effect (m7-plan 4.4).
    Declared(DeclaredChoice),
}

/// A change animated by a declared effect.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DeclaredChoice {
    /// The declared effect's ID.
    pub(crate) effect: u32,
    /// What runs when fx has no such effect, or no context to start it from: what the rules
    /// chose without it.
    pub(crate) otherwise: Box<TransitionChoice>,
    /// The trigger's resolved duration, curve and params (the rule's spec, else the
    /// configured default): the start context's.
    pub(crate) timing: Option<TransitionSpec>,
    /// What the effect starts from, gathered by the app as the change happens.
    pub(crate) context: Option<Box<StartContext>>,
}

impl TransitionChoice {
    /// The rules of transitions: the first of `said` (a command's transition, then the
    /// rules') that says something decides; when none does, kokeWM's `configured` default
    /// (`None`: at once). A declared effect's choice keeps what the rest would choose.
    pub(crate) fn choose(
        said: impl IntoIterator<Item = Said>,
        configured: Option<&TransitionSpec>,
    ) -> Self {
        let mut said = said.into_iter();
        while let Some(say) = said.next() {
            match say {
                Said::Nothing => {}
                Said::AtOnce => return Self::AtOnce,
                Said::Animate(spec) => return Self::Animate(spec),
                Said::Declared {
                    effect,
                    otherwise,
                    timing: own,
                } => {
                    let rest: Vec<Said> = std::iter::once(*otherwise).chain(said).collect();
                    let otherwise = Self::choose(rest, configured);
                    let timing = match &otherwise {
                        Self::Animate(spec) => Some(spec.clone()),
                        _ => configured.cloned(),
                    };
                    // The source's own duration and curve come before config.toml's (J-6172);
                    // without a configured spec, only the timing of the one made is read.
                    let timing = match (own, timing) {
                        (Some((duration, curve)), Some(spec)) => Some(TransitionSpec {
                            duration,
                            curve,
                            ..spec
                        }),
                        (Some((duration, curve)), None) => Some(TransitionSpec {
                            effect: EffectKind::Fade,
                            duration,
                            curve,
                            params: None,
                        }),
                        (None, timing) => timing,
                    };
                    return Self::Declared(DeclaredChoice {
                        effect,
                        otherwise: Box::new(otherwise),
                        timing,
                        context: None,
                    });
                }
            }
        }
        configured.map_or(Self::AtOnce, |spec| Self::Animate(spec.clone()))
    }

    /// The built-in choice this one comes to when no declared effect runs.
    pub(crate) fn built_in(&self) -> &TransitionChoice {
        match self {
            Self::Declared(declared) => declared.otherwise.built_in(),
            other => other,
        }
    }
}

/// A kind of change kokeWM's configuration has a default transition for (m4-plan 4.6's
/// rows).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "closes (N4), states and snaps (V3–V5), group switches (V4)"
    )
)]
pub(crate) enum Trigger {
    /// A window opens (maps).
    Open,
    /// A window closes.
    Close,
    /// A window is minimized or restored.
    Minimize,
    /// A window's size state changes, or the policy places it.
    State,
    /// An output switches its group.
    GroupSwitch,
    /// A snap puts a window.
    Snap,
}

/// kokeWM's configured default transitions (config.toml's `[animations]`): what a change
/// does when no source of the rules says anything. Size states and snaps are at once.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TransitionDefaults {
    open: Option<TransitionSpec>,
    close: Option<TransitionSpec>,
    minimize: Option<TransitionSpec>,
    group_switch: Option<TransitionSpec>,
}

impl TransitionDefaults {
    /// Every change at once.
    pub(crate) const AT_ONCE: Self = Self {
        open: None,
        close: None,
        minimize: None,
        group_switch: None,
    };

    #[cfg(test)]
    /// Wayfire's values in the user's configuration (m4-plan E1–E4, E8): open zoom 400 ms
    /// circle, close zap 250 ms linear, minimize squeezimize 500 ms sigmoid, group switch
    /// slide 300 ms circle with a gap of 20.
    pub(crate) fn wayfire() -> Self {
        let spec = |effect, ms, curve, params| {
            Some(TransitionSpec {
                effect,
                duration: Duration::from_millis(ms),
                curve,
                params,
            })
        };
        Self {
            open: spec(EffectKind::Zoom, 400, Curve::wf_circle(), None),
            close: spec(EffectKind::Zap, 250, Curve::wf_linear(), None),
            minimize: spec(EffectKind::Squeezimize, 500, Curve::wf_sigmoid(), None),
            group_switch: spec(
                EffectKind::Slide,
                300,
                Curve::wf_circle(),
                Some(EffectParams::Slide { gap_px: 20 }),
            ),
        }
    }

    /// Makes `spec` the default transition of `trigger` (`None`: at once). Size states and
    /// snaps stay at once.
    pub(crate) fn set(&mut self, trigger: Trigger, spec: Option<TransitionSpec>) {
        match trigger {
            Trigger::Open => self.open = spec,
            Trigger::Close => self.close = spec,
            Trigger::Minimize => self.minimize = spec,
            Trigger::GroupSwitch => self.group_switch = spec,
            Trigger::State | Trigger::Snap => {}
        }
    }

    /// The default transition of `trigger`; `None`: at once.
    pub(crate) fn of(&self, trigger: Trigger) -> Option<&TransitionSpec> {
        match trigger {
            Trigger::Open => self.open.as_ref(),
            Trigger::Close => self.close.as_ref(),
            Trigger::Minimize => self.minimize.as_ref(),
            Trigger::GroupSwitch => self.group_switch.as_ref(),
            Trigger::State | Trigger::Snap => None,
        }
    }
}
