// SPDX-License-Identifier: GPL-3.0-or-later
//! The transitions of the contract (ADR-022 decisions 8, 9; m4-stage2-freeze 6, 7.3, 7.4):
//! which [`AnimationSpec`] kokeWM takes for a change, clamped to its caps, and which one
//! animates a change by the rules of transitions.
//!
//! | What changes | 1. the command's | 2. the rules (`SetAnimationRules`) | 3. kokeWM's configuration |
//! |---|---|---|---|
//! | a window opens | `ManageReply.open` | trigger `Open` (version 4) | `open` |
//! | a window closes | — | trigger `Close` | `close` |
//! | the policy minimizes or restores a window | `SetMinimized.transition` | — | `minimize` |
//! | the client minimizes a window | — | trigger `Minimize` | `minimize` |
//! | a window is restored otherwise | — | trigger `Restore` (version 4), then `Minimize` | `minimize` |
//! | the policy sets a size state or a place | `SetState.transition`, `Place.transition` | — | at once |
//! | the client maximizes or fullscreens a window (a taskbar too, and the maximize button of kokeWM's decoration) | — | trigger `State` | at once |
//! | a group switch | `ActivateGroup.transition`, `ActivateGroupReply.transition` | trigger `GroupSwitch` (version 4), a rule for every window | `group` |
//! | a snap | `SnapZone.transition` | — | at once |
//!
//! A column that does not specify one (absent, [`Effect::Unspecified`] without a declared
//! effect, or refused) goes on to the next; [`Effect::None`] stops at once.
//!
//! | Kind of change | The effects it takes (and `None`) |
//! |---|---|
//! | [`Kind::Open`] | `Fade`, `Zoom` |
//! | [`Kind::Close`] | `Fade`, `Zoom`, `Zap` |
//! | [`Kind::Minimize`] | `Fade`, `Zoom`, `Squeezimize` |
//! | [`Kind::Resize`] (a size state, a place, a snap) | `Crossfade` |
//! | [`Kind::GroupSwitch`] | `Slide` |

use crate::check::Rejected;
use crate::contract::{
    AnimationRule, AnimationSpec, AnimationTrigger, CubicBezier, Curve, Effect, EffectId,
    EffectParams, Rect, SlideParams, Spring, SqueezimizeParams, WindowInfo, WindowMatch,
    WindowRole, ZoomParams,
};

/// The longest a transition takes, in milliseconds: longer ones are clamped to it.
pub const MAX_DURATION_MS: u32 = 5000;

/// The fewest and the most values of a [`Curve::Lut`](crate::contract::Curve::Lut).
pub const LUT_VALUES: std::ops::RangeInclusive<usize> = 2..=64;

/// The widest gap of a slide, in logical pixels: wider ones are clamped to it.
pub const MAX_GAP_PX: u32 = 1000;

/// What a transition animates, which decides the effects it may have.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A window opens.
    Open,
    /// A window closes.
    Close,
    /// A window is minimized or restored.
    Minimize,
    /// A window's size state or place changes, or a snap puts it.
    Resize,
    /// An output switches its group.
    GroupSwitch,
}

impl Kind {
    /// The kind of change a rule's `trigger` animates.
    pub fn of(trigger: AnimationTrigger) -> Self {
        match trigger {
            AnimationTrigger::Close => Self::Close,
            AnimationTrigger::Minimize => Self::Minimize,
            AnimationTrigger::State => Self::Resize,
            AnimationTrigger::Open => Self::Open,
            AnimationTrigger::GroupSwitch => Self::GroupSwitch,
            AnimationTrigger::Restore => Self::Minimize,
        }
    }
}

/// `spec` as kokeWM takes it for a change of `kind`: clamped to the caps, or `None` when it
/// specifies nothing ([`Effect::Unspecified`] and no declared effect). A spec that names a
/// declared effect (`user_effect`, run instead of `effect`) specifies it even when `effect` is
/// unspecified; its params, which go into the declared effect's start context, are then
/// checked as their own effect's. Refused (not finite, a curve kokeWM cannot follow,
/// parameters of another effect, an effect not for `kind`): the caller goes on as if it
/// specified nothing, and says why.
pub fn check(spec: AnimationSpec, kind: Kind) -> Result<Option<AnimationSpec>, Rejected> {
    let AnimationSpec {
        effect,
        duration_ms,
        curve,
        params,
        user_effect,
    } = spec;
    if effect == Effect::Unspecified && user_effect.is_none() {
        return Ok(None);
    }
    if !takes(kind, effect) {
        return Err(Rejected::EffectNotFor { effect, kind });
    }
    Ok(Some(AnimationSpec {
        effect,
        duration_ms: duration_ms.min(MAX_DURATION_MS),
        curve: curve.map(checked_curve).transpose()?,
        params: params
            .map(|p| checked_params(params_effect(effect, &p), p))
            .transpose()?,
        user_effect,
    }))
}

/// The effect whose params `params` are checked as: `effect`'s, or with `effect` unspecified
/// (a declared effect alone) their own effect's.
fn params_effect(effect: Effect, params: &EffectParams) -> Effect {
    match (effect, params) {
        (Effect::Unspecified, EffectParams::Zoom(_)) => Effect::Zoom,
        (Effect::Unspecified, EffectParams::Slide(_)) => Effect::Slide,
        (Effect::Unspecified, EffectParams::Squeezimize(_)) => Effect::Squeezimize,
        _ => effect,
    }
}

/// Whether a change of `kind` takes `effect` (the second table of the module).
fn takes(kind: Kind, effect: Effect) -> bool {
    use Effect::{Crossfade, Fade, None, Slide, Squeezimize, Unspecified, Zap, Zoom};
    match effect {
        Unspecified | None => true,
        Fade | Zoom => matches!(kind, Kind::Open | Kind::Close | Kind::Minimize),
        Zap => kind == Kind::Close,
        Squeezimize => kind == Kind::Minimize,
        Crossfade => kind == Kind::Resize,
        Slide => kind == Kind::GroupSwitch,
    }
}

/// `curve` as kokeWM follows it, clamped; refused when it cannot follow it.
pub(crate) fn checked_curve(curve: Curve) -> Result<Curve, Rejected> {
    Ok(match curve {
        Curve::Spring(Spring {
            stiffness,
            damping,
            mass,
        }) => {
            let positive = |v: f64| v.is_finite() && v > 0.0;
            if !(positive(stiffness) && positive(damping) && positive(mass)) {
                return Err(Rejected::BadCurve(
                    "a spring's values are positive and finite",
                ));
            }
            curve
        }
        Curve::Bezier(CubicBezier { x1, y1, x2, y2 }) => {
            if ![x1, y1, x2, y2].iter().all(|v| v.is_finite()) {
                return Err(Rejected::BadCurve("a Bézier curve's points are finite"));
            }
            Curve::Bezier(CubicBezier {
                x1: x1.clamp(0.0, 1.0),
                y1,
                x2: x2.clamp(0.0, 1.0),
                y2,
            })
        }
        Curve::Lut(ref values) => {
            if !LUT_VALUES.contains(&values.len()) {
                return Err(Rejected::BadCurve("a LUT has 2 to 64 values"));
            }
            if !values.iter().all(|v| v.is_finite()) {
                return Err(Rejected::BadCurve("a LUT's values are finite"));
            }
            curve
        }
    })
}

fn checked_params(effect: Effect, params: EffectParams) -> Result<EffectParams, Rejected> {
    Ok(match (effect, params) {
        (Effect::Zoom, EffectParams::Zoom(ZoomParams { from_scale })) => {
            if !from_scale.is_finite() {
                return Err(Rejected::NotFinite);
            }
            if from_scale <= 0.0 {
                return Err(Rejected::ScaleNotPositive);
            }
            EffectParams::Zoom(ZoomParams {
                from_scale: from_scale.min(1.0),
            })
        }
        (Effect::Slide, EffectParams::Slide(SlideParams { gap_px })) => {
            EffectParams::Slide(SlideParams {
                gap_px: gap_px.min(MAX_GAP_PX),
            })
        }
        (Effect::Squeezimize, EffectParams::Squeezimize(SqueezimizeParams { target })) => {
            if let Some(Rect {
                x,
                y,
                width,
                height,
            }) = target
            {
                if ![x, y, width, height].iter().all(|v| v.is_finite()) {
                    return Err(Rejected::NotFinite);
                }
                if width < 0.0 || height < 0.0 {
                    return Err(Rejected::NegativeSize);
                }
            }
            params
        }
        _ => return Err(Rejected::ParamsOfAnotherEffect(effect)),
    })
}

/// How a change is animated, as the rules of transitions chose.
#[derive(Clone, Debug, PartialEq)]
pub enum Chosen {
    /// At once ([`Effect::None`], specified).
    AtOnce,
    /// As this spec says (checked), with a built-in effect.
    Animate(AnimationSpec),
    /// The declared effect the spec names (`user_effect`) runs: the spec's duration, curve and
    /// params go into its start context, and its `effect` is what stands in wherever the
    /// declared effect does not run.
    Declared(AnimationSpec),
    /// Nothing specified it: kokeWM's configuration decides.
    Configured,
}

/// The effects the policy declared, as a choice of a transition asks of them (the app holds
/// the set; m7-plan 4.9, J-5950).
pub trait DeclaredEffects {
    /// Whether the set holds the effect `id` now.
    fn declares(&self, id: EffectId) -> bool;
}

/// No effect declared: kokeWM's own set, or a session before version 4.
#[derive(Copy, Clone, Debug, Default)]
pub struct NoDeclaredEffects;

impl DeclaredEffects for NoDeclaredEffects {
    fn declares(&self, _: EffectId) -> bool {
        false
    }
}

/// The choice of a column that is a command's (already checked) transition. A spec that
/// names an effect `declared` holds chooses it ([`Chosen::Declared`]), whatever its `effect`;
/// one that names an effect the set does not hold (forgotten, refused, never declared) is
/// the same spec without it, its `effect` deciding (J-5950).
pub fn by_command(spec: Option<&AnimationSpec>, declared: &impl DeclaredEffects) -> Chosen {
    let Some(spec) = spec else {
        return Chosen::Configured;
    };
    if spec.user_effect.is_some_and(|id| declared.declares(id)) {
        return Chosen::Declared(spec.clone());
    }
    match spec.effect {
        Effect::Unspecified => Chosen::Configured,
        Effect::None => Chosen::AtOnce,
        _ => Chosen::Animate(AnimationSpec {
            user_effect: None,
            ..spec.clone()
        }),
    }
}

/// The choice of the rules (already checked) for what `trigger` does to `window`: the first
/// rule of the trigger that matches the window, its spec chosen as [`by_command`] chooses
/// with the effects `declared` holds.
pub fn by_rules(
    trigger: AnimationTrigger,
    window: &WindowInfo,
    rules: &[AnimationRule],
    declared: &impl DeclaredEffects,
) -> Chosen {
    let role = if window.parent.is_some() {
        WindowRole::Dialog
    } else {
        WindowRole::Normal
    };
    let matches = |m: &WindowMatch| {
        (m.app_id.is_empty() || m.app_id == window.app_id)
            && (m.roles.is_empty() || m.roles.contains(&role))
    };
    by_command(
        rules
            .iter()
            .find(|rule| rule.trigger == trigger && rule.window_match.as_ref().is_none_or(matches))
            .map(|rule| &rule.spec),
        declared,
    )
}

#[cfg(test)]
mod tests {
    use super::{
        Chosen, DeclaredEffects, Kind, MAX_DURATION_MS, MAX_GAP_PX, NoDeclaredEffects, by_command,
        by_rules, check,
    };
    use crate::check::Rejected;
    use crate::contract::{
        AnimationRule, AnimationSpec, AnimationTrigger, CubicBezier, Curve, Effect, EffectId,
        EffectParams, PolicyWindowId, Rect, SlideParams, Spring, SqueezimizeParams, WindowInfo,
        WindowMatch, WindowRole, WindowState, ZoomParams,
    };

    fn spec(effect: Effect) -> AnimationSpec {
        AnimationSpec {
            effect,
            duration_ms: 300,
            curve: None,
            params: None,
            user_effect: None,
        }
    }

    fn with_curve(curve: Curve) -> AnimationSpec {
        AnimationSpec {
            curve: Some(curve),
            ..spec(Effect::Fade)
        }
    }

    fn with_params(effect: Effect, params: EffectParams) -> AnimationSpec {
        AnimationSpec {
            params: Some(params),
            ..spec(effect)
        }
    }

    fn bezier(x1: f64, y1: f64, x2: f64, y2: f64) -> Curve {
        Curve::Bezier(CubicBezier { x1, y1, x2, y2 })
    }

    fn spring(stiffness: f64, damping: f64, mass: f64) -> Curve {
        Curve::Spring(Spring {
            stiffness,
            damping,
            mass,
        })
    }

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    /// CX2-2: a spec that leaves the built-in effect unspecified but names a declared effect
    /// specifies that one: it is kept, clamped and checked, for any kind of change; its params
    /// (which go into the declared effect's start context) are checked as their own effect's.
    /// Without a declared effect it specifies nothing, whatever else it holds.
    #[test]
    fn a_declared_effect_alone_is_a_spec() {
        let declared = |params| AnimationSpec {
            duration_ms: MAX_DURATION_MS + 1,
            user_effect: Some(EffectId(3)),
            params,
            ..spec(Effect::Unspecified)
        };
        for kind in [Kind::Open, Kind::Resize, Kind::GroupSwitch] {
            assert_eq!(
                check(declared(None), kind),
                Ok(Some(AnimationSpec {
                    duration_ms: MAX_DURATION_MS,
                    ..declared(None)
                }))
            );
        }
        let zoom = |from_scale| Some(EffectParams::Zoom(ZoomParams { from_scale }));
        assert_eq!(
            check(declared(zoom(4.0)), Kind::Close),
            Ok(Some(AnimationSpec {
                duration_ms: MAX_DURATION_MS,
                ..declared(zoom(1.0))
            }))
        );
        assert_eq!(
            check(declared(zoom(-1.0)), Kind::Close),
            Err(Rejected::ScaleNotPositive)
        );
        assert_eq!(
            check(
                AnimationSpec {
                    curve: Some(spring(f64::NAN, 1.0, 1.0)),
                    ..declared(None)
                },
                Kind::Open
            ),
            Err(Rejected::BadCurve(
                "a spring's values are positive and finite"
            ))
        );
        assert_eq!(
            check(
                AnimationSpec {
                    curve: Some(spring(f64::NAN, 1.0, 1.0)),
                    ..spec(Effect::Unspecified)
                },
                Kind::Open
            ),
            Ok(None)
        );
    }

    /// The caps of m4-stage2-freeze 6: what is over them is clamped.
    #[test]
    fn a_spec_over_the_caps_is_clamped() {
        let cases = [
            (
                AnimationSpec {
                    duration_ms: 9000,
                    ..spec(Effect::Fade)
                },
                AnimationSpec {
                    duration_ms: MAX_DURATION_MS,
                    ..spec(Effect::Fade)
                },
            ),
            (
                with_curve(bezier(-0.5, -2.0, 1.5, 3.0)),
                with_curve(bezier(0.0, -2.0, 1.0, 3.0)),
            ),
            (
                with_params(
                    Effect::Zoom,
                    EffectParams::Zoom(ZoomParams { from_scale: 1.5 }),
                ),
                with_params(
                    Effect::Zoom,
                    EffectParams::Zoom(ZoomParams { from_scale: 1.0 }),
                ),
            ),
            (
                with_params(
                    Effect::Slide,
                    EffectParams::Slide(SlideParams { gap_px: 5000 }),
                ),
                with_params(
                    Effect::Slide,
                    EffectParams::Slide(SlideParams { gap_px: MAX_GAP_PX }),
                ),
            ),
        ];
        for (asked, taken) in cases {
            let kind = match asked.effect {
                Effect::Zoom => Kind::Open,
                Effect::Slide => Kind::GroupSwitch,
                _ => Kind::Close,
            };
            assert_eq!(check(asked.clone(), kind), Ok(Some(taken)), "{asked:?}");
        }
    }

    #[test]
    fn a_spec_kokewm_cannot_follow_is_refused() {
        let lut = |n: usize| Curve::Lut(vec![0.5; n]);
        let refused = [
            with_curve(bezier(0.0, f64::NAN, 1.0, 1.0)),
            with_curve(bezier(f64::INFINITY, 0.0, 1.0, 1.0)),
            with_curve(lut(1)),
            with_curve(lut(65)),
            with_curve(Curve::Lut(vec![0.0, f32::NAN, 1.0])),
            with_curve(spring(0.0, 1.0, 1.0)),
            with_curve(spring(1.0, -1.0, 1.0)),
            with_curve(spring(1.0, 1.0, f64::INFINITY)),
        ];
        for asked in refused {
            assert!(
                matches!(
                    check(asked.clone(), Kind::Close),
                    Err(Rejected::BadCurve(_))
                ),
                "{asked:?}"
            );
        }
        assert!(check(with_curve(lut(2)), Kind::Close).is_ok());
        assert!(check(with_curve(lut(64)), Kind::Close).is_ok());
        let zoom =
            |from_scale| with_params(Effect::Zoom, EffectParams::Zoom(ZoomParams { from_scale }));
        assert_eq!(
            check(zoom(0.0), Kind::Open),
            Err(Rejected::ScaleNotPositive)
        );
        assert_eq!(check(zoom(f64::NAN), Kind::Open), Err(Rejected::NotFinite));
        let squeeze = |target| {
            with_params(
                Effect::Squeezimize,
                EffectParams::Squeezimize(SqueezimizeParams {
                    target: Some(target),
                }),
            )
        };
        assert_eq!(
            check(squeeze(rect(f64::NAN, 0.0, 1.0, 1.0)), Kind::Minimize),
            Err(Rejected::NotFinite)
        );
        assert_eq!(
            check(squeeze(rect(0.0, 0.0, -1.0, 1.0)), Kind::Minimize),
            Err(Rejected::NegativeSize)
        );
        assert!(check(squeeze(rect(10.0, 1000.0, 0.0, 0.0)), Kind::Minimize).is_ok());
    }

    #[test]
    fn parameters_of_another_effect_refuse_the_spec() {
        let slide = EffectParams::Slide(SlideParams { gap_px: 20 });
        assert_eq!(
            check(with_params(Effect::Zoom, slide), Kind::Open),
            Err(Rejected::ParamsOfAnotherEffect(Effect::Zoom))
        );
        let zoom = EffectParams::Zoom(ZoomParams { from_scale: 0.5 });
        for effect in [Effect::None, Effect::Fade, Effect::Zap, Effect::Crossfade] {
            let kind = if effect == Effect::Crossfade {
                Kind::Resize
            } else {
                Kind::Close
            };
            assert_eq!(
                check(with_params(effect, zoom), kind),
                Err(Rejected::ParamsOfAnotherEffect(effect)),
                "{effect:?} has no parameters"
            );
        }
    }

    /// m4-stage2-freeze 7.4: the effects each kind of change takes; NONE everywhere.
    #[test]
    fn each_kind_of_change_takes_its_effects() {
        use Effect::{Crossfade, Fade, None, Slide, Squeezimize, Zap, Zoom};
        let takes = [
            (Kind::Open, vec![None, Fade, Zoom]),
            (Kind::Close, vec![None, Fade, Zoom, Zap]),
            (Kind::Minimize, vec![None, Fade, Zoom, Squeezimize]),
            (Kind::Resize, vec![None, Crossfade]),
            (Kind::GroupSwitch, vec![None, Slide]),
        ];
        for (kind, effects) in takes {
            for effect in [None, Fade, Zoom, Zap, Squeezimize, Slide, Crossfade] {
                let got = check(spec(effect), kind);
                if effects.contains(&effect) {
                    assert_eq!(got, Ok(Some(spec(effect))), "{kind:?} takes {effect:?}");
                } else {
                    assert_eq!(
                        got,
                        Err(Rejected::EffectNotFor { effect, kind }),
                        "{kind:?} does not take {effect:?}"
                    );
                }
            }
        }
    }

    /// EFFECT_UNSPECIFIED (the wire's 0) specifies nothing, whatever else the spec says.
    #[test]
    fn an_unspecified_effect_specifies_nothing() {
        let unspecified = with_params(
            Effect::Unspecified,
            EffectParams::Slide(SlideParams { gap_px: 9 }),
        );
        assert_eq!(check(unspecified, Kind::Open), Ok(None));
    }

    #[test]
    fn a_command_s_transition_chooses_or_goes_on() {
        assert_eq!(by_command(None, &NoDeclaredEffects), Chosen::Configured);
        assert_eq!(
            by_command(Some(&spec(Effect::None)), &NoDeclaredEffects),
            Chosen::AtOnce
        );
        assert_eq!(
            by_command(Some(&spec(Effect::Zoom)), &NoDeclaredEffects),
            Chosen::Animate(spec(Effect::Zoom))
        );
    }

    fn window(app_id: &str, dialog: bool) -> WindowInfo {
        WindowInfo {
            id: PolicyWindowId {
                index: 1,
                generation: 0,
            },
            app_id: app_id.into(),
            title: String::new(),
            rect: rect(0.0, 0.0, 10.0, 10.0),
            output: None,
            state: WindowState::Normal,
            minimized: false,
            hidden_by_policy: false,
            parent: dialog.then_some(PolicyWindowId {
                index: 9,
                generation: 0,
            }),
            home: None,
            tag: String::new(),
            group: None,
            modal: false,
            toplevel_tag: String::new(),
            toplevel_description: String::new(),
        }
    }

    fn rule(
        trigger: AnimationTrigger,
        app_id: &str,
        roles: &[WindowRole],
        effect: Effect,
    ) -> AnimationRule {
        AnimationRule {
            trigger,
            window_match: Some(WindowMatch {
                app_id: app_id.into(),
                roles: roles.to_vec(),
            }),
            spec: spec(effect),
        }
    }

    /// The first rule of the trigger that matches wins; a rule that specifies nothing goes on
    /// to the configuration, not to the next rule.
    #[test]
    fn the_first_rule_that_matches_chooses() {
        use AnimationTrigger::{Close, Minimize};
        let rules = [
            rule(Minimize, "", &[], Effect::Squeezimize),
            rule(Close, "foot", &[WindowRole::Dialog], Effect::Fade),
            rule(Close, "foot", &[], Effect::Zap),
            rule(Close, "mpv", &[], Effect::Unspecified),
            rule(Close, "", &[], Effect::None),
            rule(Close, "", &[], Effect::Zoom),
        ];
        let cases = [
            (
                Close,
                window("foot", true),
                Chosen::Animate(spec(Effect::Fade)),
            ),
            (
                Close,
                window("foot", false),
                Chosen::Animate(spec(Effect::Zap)),
            ),
            (Close, window("mpv", false), Chosen::Configured),
            (Close, window("gimp", true), Chosen::AtOnce),
            (
                Minimize,
                window("gimp", false),
                Chosen::Animate(spec(Effect::Squeezimize)),
            ),
            (
                AnimationTrigger::State,
                window("foot", false),
                Chosen::Configured,
            ),
        ];
        for (trigger, window, chosen) in cases {
            assert_eq!(
                by_rules(trigger, &window, &rules, &NoDeclaredEffects),
                chosen,
                "{trigger:?} {window:?}"
            );
        }
        let every = AnimationRule {
            window_match: None,
            ..rule(Close, "", &[], Effect::Fade)
        };
        assert_eq!(
            by_rules(Close, &window("x", false), &[every], &NoDeclaredEffects),
            Chosen::Animate(spec(Effect::Fade))
        );
        assert_eq!(
            by_rules(Close, &window("x", false), &[], &NoDeclaredEffects),
            Chosen::Configured
        );
    }

    /// The tests' declared set: the ids it holds.
    struct Holds(&'static [u32]);

    impl DeclaredEffects for Holds {
        fn declares(&self, id: EffectId) -> bool {
            self.0.contains(&id.0)
        }
    }

    fn naming(effect: Effect, id: u32) -> AnimationSpec {
        AnimationSpec {
            user_effect: Some(EffectId(id)),
            ..spec(effect)
        }
    }

    /// J-5950: a command's spec that names a declared effect chooses it, whatever its built-in
    /// `effect` (unspecified, none or one); one that names an effect the set does not hold is
    /// the same spec without it, its `effect` deciding.
    #[test]
    fn a_command_s_spec_naming_a_declared_effect_chooses_it() {
        let held = Holds(&[3]);
        for effect in [Effect::Unspecified, Effect::None, Effect::Fade] {
            assert_eq!(
                by_command(Some(&naming(effect, 3)), &held),
                Chosen::Declared(naming(effect, 3)),
                "{effect:?}"
            );
        }
        assert_eq!(
            by_command(Some(&naming(Effect::Fade, 4)), &held),
            Chosen::Animate(spec(Effect::Fade))
        );
        assert_eq!(
            by_command(Some(&naming(Effect::None, 4)), &held),
            Chosen::AtOnce
        );
        assert_eq!(
            by_command(Some(&naming(Effect::Unspecified, 4)), &held),
            Chosen::Configured
        );
        assert_eq!(
            by_command(Some(&naming(Effect::Zoom, 3)), &NoDeclaredEffects),
            Chosen::Animate(spec(Effect::Zoom))
        );
    }

    /// J-5950: the first rule that matches chooses as a command's spec does, with the set: a
    /// rule naming a forgotten effect is chosen still (the first that matches), with its
    /// built-in `effect`.
    #[test]
    fn the_rules_choose_the_spec_naming_a_declared_effect() {
        use AnimationTrigger::Close;
        let rules = [AnimationRule {
            trigger: Close,
            window_match: None,
            spec: naming(Effect::Zap, 7),
        }];
        let window = window("x", false);
        assert_eq!(
            by_rules(Close, &window, &rules, &Holds(&[7])),
            Chosen::Declared(naming(Effect::Zap, 7))
        );
        assert_eq!(
            by_rules(Close, &window, &rules, &Holds(&[1])),
            Chosen::Animate(spec(Effect::Zap))
        );
    }
}
