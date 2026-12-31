// SPDX-License-Identifier: GPL-3.0-or-later
//! The windows as fx draws them on each output's frame (ADR-027 decisions 1, 2, 7): the
//! transitions of windows shown and hidden, the windows of a frame with their looks, and
//! the frames the animations ask for.
//!
//! The window manager says which windows are shown; fx adds those it still draws on their
//! way out (a window minimized as it fades). Each frame samples fx at its own target
//! (ADR-006 decision 4). A frame that drew a window in motion asks its output for the next
//! frame ([`RedrawRequests::animating`](crate::app::redraw::RedrawRequests)), as does a frame
//! that did not draw a window resting on its output because fx draws it in motion elsewhere
//! (its way in from another output: judgment-log 146.7); the frame that draws every window at
//! its end asks for none, so a quiet desktop draws nothing.

use std::collections::BTreeSet;

use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_time::{Clock as _, MonoTime};

use crate::app::State;
use crate::app::effects::Effect;
use crate::app::presentation::Redraw;
use crate::app::transitions::TransitionTarget;
use crate::elements::scene::{SceneCrossfade, SceneSample, SceneSnapshot, SceneWindow};
use crate::fx::{EffectKind, EffectParams, Said, TransitionChoice, Trigger, VisualState};
use crate::input::OutputId;
use crate::wm::WindowId;
use crate::wm::ops::WindowMode;
use koke_policy::contract::AnimationTrigger;

#[cfg(all(test, feature = "testkit"))]
mod tests;

impl State {
    /// Makes `defaults` the transitions of changes that no source of the rules of
    /// transitions animates (config.toml's `[animations]`).
    #[cfg(test)]
    pub(crate) fn set_transition_defaults(&mut self, defaults: crate::fx::TransitionDefaults) {
        self.transition_defaults = defaults;
    }

    /// The configuration's `[animations]` took effect: the transitions of the changes, the
    /// overlay panels' fade, and the start's fade (only before the first frame). Its
    /// `[effects.wobbly]` is the declared Wobbly's (config.toml's values by their paths) and
    /// its rule's (`enabled`), read as a move starts (`app::effects::simulations`).
    ///
    /// The crate's own tests (their runtimes too) animate nothing that they do not set
    /// themselves, unless they ask for the configuration's ([`Self::animate_as_configured`]):
    /// their frames and pixels are those of the changes' ends.
    pub(in crate::app) fn animations_configured(&mut self) {
        #[cfg(test)]
        let animations = if self.animate_as_configured {
            &self.config().animations
        } else {
            &crate::config::AnimationsConfig::AT_ONCE
        };
        #[cfg(not(test))]
        let animations = &self.config().animations;
        let defaults = crate::app::effects::animations::transition_defaults(animations);
        let layer_fade = crate::app::effects::animations::layer_fade(animations);
        let startup = crate::app::effects::animations::startup(animations);
        let animated = !animations.is_at_once();
        self.agent_ui.set_animated(animated);
        self.transition_defaults = defaults;
        self.layer_fade = layer_fade;
        self.fx.set_startup(startup);
    }

    /// A test's state animates as its configuration says from now on (see
    /// [`Self::animations_configured`]).
    #[cfg(test)]
    pub(crate) fn animate_as_configured(&mut self) {
        self.animate_as_configured = true;
        self.animations_configured();
        self.declared_config_applied();
    }

    /// What fx has under way: the ghosts, crossfades and wobbles a device loss comes in the
    /// middle of.
    pub(crate) fn fx_under_way(&self) -> crate::fx::UnderWay {
        self.fx.under_way()
    }

    /// fx, for the tests that read it.
    #[cfg(test)]
    pub(crate) fn fx(&self) -> &crate::fx::Fx<super::closing::FxImage> {
        &self.fx
    }

    /// fx, for the tests that drive it as the changes to come will (wobbly drags: E5).
    #[cfg(test)]
    pub(crate) fn fx_mut(&mut self) -> &mut crate::fx::Fx<super::closing::FxImage> {
        &mut self.fx
    }

    /// Window `id` was shown by a change of `trigger` (it opened, or was restored): it
    /// animates in as the rules of transitions choose from `said` (a command's transition,
    /// then the rules') and the configured defaults. An opening takes its launch origin
    /// (`app::activation`), once for the window's map, and asks the rules of trigger OPEN
    /// after the command's transition (version 4).
    pub(super) fn animate_shown(
        &mut self,
        id: WindowId,
        trigger: Trigger,
        said: impl IntoIterator<Item = Said>,
    ) {
        let rules = if trigger == Trigger::Open {
            let _origin = self.take_launch_origin(id);
            self.said_by_rules(RULES_OF_OPEN, id)
        } else {
            Vec::new()
        };
        let said = said.into_iter().chain(rules);
        let choice = TransitionChoice::choose(said, self.transition_defaults.of(trigger));
        let choice = self.through_effect_source(choice);
        let choice = self.with_squeeze_target(id, choice);
        let choice = self.standing_in(trigger, choice);
        let choice = self.with_start_context(id, trigger, true, choice);
        let choice = self.admitted(choice);
        self.fx.show(id, &choice, self.clock.now());
        self.redraw_moved();
    }

    /// Window `id` was hidden by a change of `trigger` (it was minimized): it is drawn on
    /// as it animates out, as [`Self::animate_shown`] chooses.
    pub(super) fn animate_hidden(
        &mut self,
        id: WindowId,
        trigger: Trigger,
        said: impl IntoIterator<Item = Said>,
    ) {
        let choice = TransitionChoice::choose(said, self.transition_defaults.of(trigger));
        let choice = self.through_effect_source(choice);
        let choice = self.with_squeeze_target(id, choice);
        let choice = self.standing_in(trigger, choice);
        let choice = self.with_start_context(id, trigger, false, choice);
        let choice = self.admitted(choice);
        self.fx.hide(id, &choice, self.clock.now());
        self.redraw_moved();
    }

    /// `choice`, or at once if it squeezes and the gate does not admit squeezimize now
    /// (ADR-027 decision 12's table; its first squeeze writes its trial marker). A declared
    /// effect the gate does not admit every heavy path of runs what the rules chose without
    /// it ([`Self::admit_declared`]).
    pub(in crate::app) fn admitted(&mut self, choice: TransitionChoice) -> TransitionChoice {
        let now = self.clock.now();
        if let TransitionChoice::Declared(declared) = &choice {
            // The set the choice was made with: the policy's, or the copy's default tier's.
            let declaration = self
                .transition_declarations()
                .1
                .shared()
                .find(|d| d.id.0 == declared.effect)
                .cloned();
            let admitted = declaration.is_none_or(|d| self.admit_declared(&d, now));
            if !admitted {
                return self.admitted(declared.otherwise.as_ref().clone());
            }
            return choice;
        }
        let squeezes =
            matches!(&choice, TransitionChoice::Animate(spec) if spec.squeeze_target().is_some());
        if squeezes && !self.admit_heavy(Effect::Squeezimize, now) {
            return TransitionChoice::AtOnce;
        }
        choice
    }

    /// `choice`, a squeezimize given the target the policy did not give it: the rectangle a
    /// taskbar shows window `id` in, as the scene is now (m6-plan W4), else the middle of the
    /// bottom edge of its output (m4-plan E3), a point it squeezes into. A window on no
    /// output and in no taskbar keeps none (it fades).
    fn with_squeeze_target(&self, id: WindowId, choice: TransitionChoice) -> TransitionChoice {
        let mut spec = match choice {
            TransitionChoice::Animate(spec) => spec,
            // What runs without a declared effect squeezes as the built-in does.
            TransitionChoice::Declared(mut declared) => {
                let otherwise =
                    std::mem::replace(&mut *declared.otherwise, TransitionChoice::AtOnce);
                *declared.otherwise = self.with_squeeze_target(id, otherwise);
                return TransitionChoice::Declared(declared);
            }
            TransitionChoice::AtOnce => return choice,
        };
        let untargeted = matches!(
            (spec.effect, spec.params),
            (
                EffectKind::Squeezimize,
                None | Some(EffectParams::Squeezimize { target: None })
            )
        );
        if !untargeted {
            return TransitionChoice::Animate(spec);
        }
        let bottom_middle = || {
            let area = self
                .windows
                .output_of(id)
                .and_then(|output| self.output_frame(output))?
                .logical_rect()
                .to_f64();
            let at = Point::new(area.left() + area.width() / 2.0, area.bottom());
            Rect::new(at, Size::new(0.0, 0.0).expect("an empty size")).ok()
        };
        if let Some(target) = self.taskbar_target(id).or_else(bottom_middle) {
            spec.params = Some(EffectParams::Squeezimize {
                target: Some(target),
            });
        }
        TransitionChoice::Animate(spec)
    }

    /// Window `id` was minimized or restored; `before`: it was shown before. If that shows
    /// or hides it, it animates so (the trigger is the minimize): as the policy's command
    /// said, else (its client's minimize, the decoration's button) as the policy's rules
    /// say, else as configured (m4-plan 4.6).
    pub(crate) fn minimize_animated(&mut self, id: WindowId, before: bool) {
        let shown = match (before, self.windows.shown_at(id).is_some()) {
            (true, false) => false,
            (false, true) => true,
            _ => {
                let _stale = self.transitions.take(TransitionTarget::Minimize(id));
                return;
            }
        };
        let said = match self.transitions.take(TransitionTarget::Minimize(id)) {
            Some(commanded) => vec![commanded.said()],
            None if shown => self.said_by_rules(RULES_OF_RESTORE, id),
            None => self.said_by_rules(RULES_OF_MINIMIZE, id),
        };
        if shown {
            self.animate_shown(id, Trigger::Minimize, said);
        } else {
            self.animate_hidden(id, Trigger::Minimize, said);
        }
    }

    /// What the policy's rules of `triggers` say of window `id`, in their order, up to the
    /// first that says something: the rules table's column 2 for a change
    /// (`koke_policy::transition`).
    fn said_by_rules(&mut self, triggers: &[AnimationTrigger], id: WindowId) -> Vec<Said> {
        let mut said = Vec::new();
        for &trigger in triggers {
            let say = self.transition_by_rules(trigger, id).said();
            let decides = say != Said::Nothing;
            said.push(say);
            if decides {
                break;
            }
        }
        said
    }

    /// Window `id` unmapped or went: fx draws nothing of it any more, and its next map opens
    /// from a launch origin of its own, straight, whatever still drags it.
    pub(super) fn forget_visual(&mut self, id: WindowId) {
        self.end_turn_of(id);
        self.fx.forget(id);
        self.straighten_unmapped_resize(id);
        self.launch_unmapped(id);
    }

    /// The system woke from a sleep: the animations jump to their ends at the next frame
    /// (ADR-006 decision 5).
    pub(crate) fn animations_woke(&mut self) {
        self.fx.woke();
    }

    /// Whether output `id`'s latest frame drew something in motion that asks for its next
    /// frame: a window or a ghost (fx), the overview or the cube, a decoration (moving now: a
    /// backend watches what starts), a live cursor, a stale glass past the blur area that
    /// waits to blur again (judgment-log 134), a button of the agent controls, a flash of the
    /// bell, an overlay of the policy's.
    pub(crate) fn output_animating(&self, id: OutputId) -> bool {
        self.output_animating_at(id, self.clock.now())
    }

    /// [`Self::output_animating`], a decoration judged moving at `target`.
    fn output_animating_at(&self, id: OutputId, target: MonoTime) -> bool {
        self.fx.needs_frame(id)
            || self.overview_needs_frame(id)
            || self.cube_needs_frame(id)
            || self.sky_needs_frame(id)
            || self.declared_draw_needs_frame(id)
            || self.decorations_animating_at(id, target)
            || self.cursor_animating(id)
            || self.kept_glasses_need_frame(id)
            || self.agent_ui_moves(id, target)
            || self.bell_needs_frame(id, target)
            || self.overlays_move(id, target)
    }

    /// Output `id`'s frame for `target` begins (its scene is made): when it is told drawn
    /// ([`Self::animation_frame_drawn`]), its decorations are judged moving at `target`, where
    /// it sampled them.
    pub(super) fn animation_frame_begun(&mut self, id: OutputId, target: MonoTime) {
        self.animation_targets.insert(id, target);
    }

    /// Output `id` went: no frame of it is told drawn any more.
    pub(in crate::app) fn animations_output_gone(&mut self, id: OutputId) {
        self.animation_targets.remove(&id);
        self.animation_ticks.remove(&id);
        self.bell_output_gone(id);
    }

    /// Output `id` redrew as `redraw`: if it drew a window in motion, it asks for the next
    /// frame. After a submitted frame that is the clock's next chance (the flip's vblank);
    /// after a frame that showed nothing new (a window that moves behind an opaque one) it is
    /// the output's next refresh, as a frame callback waits for it (J-865): a clock with no
    /// flip pending would otherwise draw again at once for the same target. A decoration is
    /// judged moving at the frame's target, not now: a late frame drawn before a motion's end
    /// and told drawn after it asks for the frame of the end, and one drawn past the end asks
    /// for none (GR-04).
    pub(crate) fn animation_frame_drawn(&mut self, id: OutputId, redraw: Redraw) {
        self.animation_ticks.remove(&id);
        let target = self
            .animation_targets
            .remove(&id)
            .unwrap_or_else(|| self.clock.now());
        if !self.output_animating_at(id, target) {
            return;
        }
        match redraw {
            Redraw::Submitted(_) => self.redraw_animating(id),
            Redraw::Unchanged => {
                self.animation_ticks.insert(id);
                self.redraw_frame_callbacks(id);
            }
        }
    }

    /// Output `id`'s clock answered what waits for its next refresh: an animation that waited
    /// for it ([`Self::animation_frame_drawn`]) asks for its frame now.
    pub(crate) fn animation_tick(&mut self, id: OutputId) {
        if self.animation_ticks.remove(&id) {
            self.redraw_animating(id);
        }
    }

    /// The windows drawn on `output` for the frame of `target`, front to back: the shown
    /// windows of its desk and those fx draws on their way out, where fx draws them; each with its frame at rest and whether it is shown. fx has begun the frame.
    pub(in crate::app) fn windows_drawn_on(
        &self,
        output: OutputId,
        target: MonoTime,
    ) -> Vec<(WindowId, Rect<f64, GlobalLogical>, bool)> {
        let desk = self.outputs.desk_of(output);
        let Some(area) = self.output_frame(output) else {
            return Vec::new();
        };
        let area = area.logical_rect().to_f64();
        self.windows
            .stacked()
            .filter(|&(id, ..)| self.windows.desk(id) == desk)
            .filter(|&(id, _, _, shown)| shown || self.fx.vanishing(id, target))
            .filter(|&(id, record, frame, _)| {
                let parts = self.drawn_at(id, record.window(), frame);
                // Picked where fx draws it (turned, scaled, its mesh), not where it rests
                // (J-1222).
                match self.windows.rect(id) {
                    Some(rest) => self
                        .fx
                        .drawn_bounds(id, rest, &parts, target)
                        .iter()
                        .any(|r| r.intersects(&area)),
                    None => parts.iter().any(|r| r.intersects(&area)),
                }
            })
            .filter_map(|(id, _, _, shown)| Some((id, self.windows.rect(id)?, shown)))
            .collect()
    }

    /// Output `output`'s frame for `target` draws `picked`
    /// ([`Self::windows_drawn_on`]): a window of its desk that is not picked but may come to it, and
    /// whose look at `target` is in motion as the picking judged it, makes the output ask for its
    /// next frame ([`crate::fx::Fx::awaits`]) while that look moves (a finite motion: until it
    /// comes in and the output draws its motion itself, or ends). It is a shown window that rests
    /// on the output (as [`Self::outputs_drawing`] has it: a crossfade brings it in from another
    /// output), or one whose change draws it off its rest, shown or hidden by it (into a taskbar
    /// on this output, or out of it). Without it, only the outputs that drew the window in motion
    /// asked, and the one it comes to was not asked again unless something else asked it
    /// (judgment-log 146.7). fx has begun the frame.
    pub(in crate::app) fn await_windows_on(
        &mut self,
        output: OutputId,
        picked: &BTreeSet<WindowId>,
        target: MonoTime,
    ) {
        let desk = self.outputs.desk_of(output);
        let awaited: Vec<(WindowId, Rect<f64, GlobalLogical>)> = (self.windows.stacked())
            .filter(|&(id, ..)| !picked.contains(&id) && !self.fx.rests(id, target))
            .filter(|&(id, ..)| self.windows.desk(id) == desk)
            .filter(|&(id, _, _, shown)| {
                let comes =
                    (shown || self.fx.vanishing(id, target)) && self.fx.leaves_its_rest(id, target);
                comes || (shown && self.outputs_drawing(id).any(|drawing| drawing == output))
            })
            .filter_map(|(id, ..)| Some((id, self.windows.rect(id)?)))
            .collect();
        for (id, rest) in awaited {
            self.fx.awaits(output, id, rest, target);
        }
    }

    /// The windows `drawn` ([`Self::windows_drawn_on`] output `output`) for the frame of
    /// `target`, with their looks there, the one an overview mode draws in front first; and
    /// how many of the front ones are fullscreen windows. fx has begun the frame.
    pub(super) fn drawn_windows(
        &mut self,
        output: OutputId,
        drawn: Vec<(WindowId, Rect<f64, GlobalLogical>, bool)>,
        target: MonoTime,
    ) -> (Vec<SceneWindow>, usize) {
        // The window an overview mode draws in front of the windows in place (the fast
        // switcher's chosen one: `fx::InPlace`).
        let mut drawn = drawn;
        if let Some(front) = self.fx.in_place().and_then(|in_place| in_place.front)
            && let Some(at) = drawn.iter().position(|&(id, ..)| id == front)
        {
            let chosen = drawn.remove(at);
            drawn.insert(0, chosen);
        }
        let fullscreen = drawn
            .iter()
            .take_while(|&&(id, _, shown)| {
                shown && self.windows.mode(id) == Some(WindowMode::Fullscreen)
            })
            .count();
        let windows = drawn
            .into_iter()
            .filter_map(|(id, rest, _)| {
                let visual = self.drawn_visual(output, id, rest, target);
                let crossfade = visual.crossfade.and_then(|t| {
                    let old = self.fx.crossfade_image(id)?;
                    Some(SceneCrossfade {
                        old: SceneSample {
                            key: old.snapshot.key(),
                            src: old.src,
                            revision: 0,
                            decodes: old.snapshot.decodes().to_vec(),
                        },
                        id: old.id.clone(),
                        t,
                        new: None,
                        old_clip: old.clip,
                    })
                });
                if crossfade.is_some() {
                    self.effect_drawn(output, Effect::Crossfade);
                }
                if let Some(effect) = bent_by(&visual) {
                    self.effect_drawn(output, effect);
                }
                let record = self.windows.get(id)?;
                Some(SceneWindow {
                    window: record.window().clone(),
                    loc: self.geometry_corner_for(id, record.window(), rest.origin()),
                    decoration: self.scene_decoration(id, record.window()),
                    visual: (!visual.is_identity()).then_some(visual),
                    layer: None,
                    crossfade,
                })
            })
            .collect();
        (windows, fullscreen)
    }

    /// How output `output` draws window `id`, whose frame rests at `rest`, on the frame of
    /// `target`: fx's look, with a declared effect's shader as the app draws it on this frame
    /// and the squeeze only while its path may run.
    pub(in crate::app) fn drawn_visual(
        &mut self,
        output: OutputId,
        id: WindowId,
        rest: Rect<f64, GlobalLogical>,
        target: MonoTime,
    ) -> VisualState {
        let visual = self.fx.sample(output, id, rest, target);
        self.drawn_look(output, visual)
    }

    /// `visual`, a look fx gives a window or a ghost, as output `output` draws it on this frame:
    /// a declared effect's shader as the app draws it, the squeeze only while its path may run.
    pub(in crate::app) fn drawn_look(
        &mut self,
        output: OutputId,
        mut visual: VisualState,
    ) -> VisualState {
        // A declared effect's shader, as the app draws it on this frame (wave G).
        if let Some(look) = visual.shader.as_mut() {
            look.drawn = self.user_shader_drawn(output, look);
        }
        // The squeeze's mesh is squeezimize's path, whatever admitted the effect that draws it
        // (a mark that names no path of its own: CX5-3, J-6288): drawn only while the gate lets
        // squeezimize run.
        if visual.squeeze.is_some() && !self.effects.may_run(Effect::Squeezimize) {
            visual.squeeze = None;
        }
        visual
    }

    /// The runtime gave the bent windows of `scene` (output `output`'s) the layers they
    /// sample (their raw layers, or their bent layers with their UI decorations: m6-plan U9):
    /// those layers are drawn for the effects that bend them. The frame's clips of the
    /// windows' clients are final then (a rounded client without its layer falls back to its
    /// rectangle); input takes them once the output submits the frame
    /// (`State::adopt_input_clips`).
    pub(crate) fn scene_layers_attached(&mut self, output: OutputId, scene: &SceneSnapshot) {
        if let Some(scale) = self.output_frame(output).map(|frame| frame.scale()) {
            let colors = crate::app::color::planned_colors();
            for w in &scene.windows {
                if let Some(ui) = w.decoration.as_ref().map(|d| &d.ui)
                    && ui.client_radii != crate::elements::effect::Radii::SQUARE
                    && ui.bent.is_none()
                    && ui.client_composite.is_none()
                    && w.layer.is_none()
                    && w.needs_client_layer(scale, &colors.window(&w.window))
                {
                    self.ui_paint
                        .client_fell_back_to_rectangle(ui.window, output);
                }
            }
        }
        let bent = |w: &&crate::elements::scene::SceneWindow| {
            w.decoration
                .as_ref()
                .map(|d| &d.ui)
                .is_some_and(|ui| ui.bent.is_some())
        };
        for window in scene
            .windows
            .iter()
            .filter(|w| w.layer.is_some() || bent(w))
        {
            if let Some(effect) = window.visual.as_ref().and_then(bent_by) {
                self.effect_layer_used(output, effect);
            }
        }
    }
}

/// The rules of a window's opening (version 4; m7-stage4-freeze 1.6).
const RULES_OF_OPEN: &[AnimationTrigger] = &[AnimationTrigger::Open];

/// The rules of a window's restore from minimized: those of trigger RESTORE (version 4), then
/// those of MINIMIZE, which animated restores before version 4 and still do when no RESTORE
/// rule matches (J-6131).
const RULES_OF_RESTORE: &[AnimationTrigger] =
    &[AnimationTrigger::Restore, AnimationTrigger::Minimize];

/// The rules of a client's minimize.
const RULES_OF_MINIMIZE: &[AnimationTrigger] = &[AnimationTrigger::Minimize];

/// The heavy effect a window drawn as `visual` is bent by, if one is: a squeeze's mesh, or a
/// wobbly one (the squeeze is drawn when both are).
fn bent_by(visual: &VisualState) -> Option<Effect> {
    if visual.squeeze.is_some() {
        Some(Effect::Squeezimize)
    } else if visual.mesh.is_some() {
        Some(Effect::Wobbly)
    } else {
        None
    }
}
