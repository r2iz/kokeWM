// SPDX-License-Identifier: GPL-3.0-or-later
//! The TTY heads that mirror another one (ADR-041). A mirror is a head like any other to KMS,
//! its clock, its color driver and its power; what differs is what it shows:
//!
//! - It shows no output of the state's table: its id is a reserved one, it has no `wl_output`,
//!   and the session lock knows it as a mirror ([`TtyHead::tell_lit`]).
//! - Its scene is one picture ([`TtyApp::mirror_scene`]): the image its [`Mirror`] composed of
//!   the scene its source handed over ([`TtyApp::hand_to_mirrors`]), and the capture
//!   indicator's badge. It is always composited, at a fixed refresh.
//! - It draws when its source drew, and when what shows around the image changed
//!   ([`TtyApp::follow_mirrors`]); after the other heads that are due.
//!
//! A head that starts or ends mirroring is made anew (`output::configure::plan`). One that
//! mirrors another head than before, or changes its transform, is changed in place
//! ([`TtyApp::lay_out_mirrors`]).

use std::rc::Rc;

use koke_geom::OutputFrame;
use koke_timing::{ClockEvent, FrameClock as _};

use super::TtyApp;
use super::heads::{DrivenHeads, TtyHead};
use super::power::HeadPower;
use crate::app::State;
use crate::app::entry::LaunchErrorKind;
use crate::app::mirroring::image::{Composed, MirrorImage, SourceScene};
use crate::app::mirroring::{Around, HidesDesktop, Mirror};
use crate::app::output_change::{MirrorChange, OutputChangeError};
use crate::app::outputs::MirrorView;
use crate::app::presentation::Redraw;
use crate::app::stop::Stop;
use crate::backend::tty::color::ConnectorColors;
use crate::backend::tty::kms::KmsSession;
use crate::backend::tty::seat::VtSwitch;
use crate::elements::scene::SceneSnapshot;
use crate::output::InvalidateReason;
use crate::output::configure::{HeadId, Shows};
use crate::output::drm::ScanoutChain;
use crate::output::render_state::FrameError;
use crate::vk_smithay::frame::is_gpu_busy;

/// What a head that mirrors shows.
pub(super) type HeadMirror = Mirror<Rc<SourceScene>, MirrorImage>;

/// The mirror a head that shows `shows` starts as; `None` for one that shows the desktop.
pub(super) fn mirror_showing(shows: Shows) -> Option<HeadMirror> {
    match shows {
        Shows::Desktop => None,
        Shows::Mirror(source) => Some(Mirror::of(Some(source))),
        Shows::Black => Some(Mirror::of(None)),
    }
}

impl<C: ScanoutChain> TtyHead<C> {
    /// Tells `state` (and the mirror the head is) that the head's screen shows something from
    /// now on, or nothing.
    pub(super) fn tell_lit(&mut self, state: &mut State, lit: bool) {
        match &mut self.mirror {
            None => state.set_output_lit(self.id, lit),
            Some(mirror) => {
                if !lit {
                    mirror.went_dark();
                }
                state.set_mirror_lit(self.id, lit);
            }
        }
    }

    /// Tells `state` that the head redrew its output, and whether something waits for its next
    /// frame: a barrier, or on a mirror (which has no surface, control or animation of the
    /// state) the scene its frame could not compose.
    pub(super) fn tell_redrawn(&self, state: &mut State, redraw: Redraw) -> bool {
        match &self.mirror {
            None => state.output_redrawn(self.id, redraw),
            Some(mirror) => mirror.has_next(),
        }
    }

    /// Tells `state` whether the head paces the clients on its output; a mirror has none.
    pub(super) fn tell_paced(&self, state: &mut State, paced: bool) {
        if self.mirror.is_none() {
            state.set_output_paced(self.id, paced);
        }
    }
}

impl<C: ScanoutChain> DrivenHeads<C> {
    /// Whether `head` is driven as a mirror.
    pub(super) fn is_mirror(&self, head: HeadId) -> bool {
        self.get(head).is_some_and(|h| h.mirror.is_some())
    }

    /// The mirrors that are on, each with its head and what it mirrors.
    fn lit_mirrors(&self) -> impl Iterator<Item = (HeadId, &HeadMirror)> {
        self.iter()
            .filter(|(_, h)| h.power == HeadPower::On)
            .filter_map(|(head, h)| Some((head, h.mirror.as_ref()?)))
    }
}

impl<C: ScanoutChain + 'static, K: KmsSession + ConnectorColors + 'static, V: VtSwitch + 'static>
    TtyApp<C, K, V>
{
    /// The scene of mirror `head`: its image in the middle of black, or black alone, and the
    /// capture indicator's badge. For a frame it `draws`, the scene handed over last is
    /// composed into the image first. `None` for a head that is no mirror.
    pub(super) fn mirror_scene(&mut self, head: HeadId, draws: bool) -> Option<SceneSnapshot> {
        if draws {
            self.compose_mirror(head);
        }
        let around = self.around_mirrors();
        let h = self.heads.get_mut(head)?;
        let target = h.output.adapt_target();
        let mirror = h.mirror.as_mut()?;
        if draws {
            mirror.drew(around);
        }
        let image = (mirror.image(around.locked)).filter(|image| image.is_for(target));
        h.locked_scene = image.is_none_or(HidesDesktop::hides_desktop);
        Some(SceneSnapshot {
            mirrored: image.map(MirrorImage::shown),
            indicator: (self.runtime.state()).indicator_on(&h.output.frame().logical_rect()),
            ..SceneSnapshot::default()
        })
    }

    /// Composes the scene `head`'s source handed over last, if one waits.
    fn compose_mirror(&mut self, head: HeadId) {
        let locked = self.runtime.state().session_locked();
        let census = self.runtime.state().census().clone();
        let Some(h) = self.heads.get_mut(head) else {
            return;
        };
        let (id, target) = (h.id, h.output.adapt_target());
        let Some(mirror) = &mut h.mirror else {
            return;
        };
        let Some(source) = mirror.take_next(locked) else {
            return;
        };
        let blurs = self.runtime.state_mut().mirror_blurs(id);
        let vk = self.runtime.renderer_mut();
        #[cfg(test)]
        let fault = self.compose_fault.take();
        #[cfg(not(test))]
        let fault: Option<FrameError> = None;
        let composed = fault.map_or_else(
            || MirrorImage::compose(mirror.image_mut(), vk, &census, &source, target, blurs),
            Err,
        );
        match composed {
            Ok(composed) => {
                mirror.composed();
                self.mirror_composed(composed);
            }
            Err(e) => {
                // Worth trying the same scene again: with a submit slot free, or without blur.
                let passes = is_gpu_busy(&e.error)
                    || (blurs && self.runtime.state_mut().mirror_blur_failed(id, &e));
                let connector = &h.name;
                if mirror.compose_failed(passes.then_some(source)) {
                    tracing::warn!(%connector, error = %e.error.with_causes(), "{NOT_COMPOSED}");
                } else {
                    tracing::debug!(%connector, error = %e.error.with_causes(), "{NOT_COMPOSED}");
                }
                self.mirror_not_composed(e);
            }
        }
    }

    /// The GPU work of a composition is tracked as a frame's: the client buffers it samples
    /// live until it is done. One that changed nothing submitted nothing, and may have staged
    /// uploads.
    fn mirror_composed(&mut self, composed: Option<Composed>) {
        let Some(composed) = composed else {
            return self.runtime.flush_uploads();
        };
        // It recorded the snapshot copies queued before it.
        self.runtime
            .state_mut()
            .effects_snapshots_recorded(composed.point, None);
        self.hold_until(composed.point, composed.client_buffers);
    }

    fn mirror_not_composed(&mut self, e: FrameError) {
        if let Some(point) = e.hold_point(self.runtime.last_submitted()) {
            self.hold_until(point, e.client_buffers);
        }
    }

    /// Hands `scene`, which `source` drew in `frame`, to its mirrors that are on: each draws it
    /// at its next chance.
    pub(super) fn hand_to_mirrors(
        &mut self,
        source: HeadId,
        scene: SceneSnapshot,
        frame: OutputFrame,
    ) {
        if !self.session.is_active() || self.stop.is_stopping() {
            return;
        }
        let mirrors: Vec<HeadId> = (self.heads.lit_mirrors())
            .filter(|(_, mirror)| mirror.source() == Some(source))
            .map(|(head, _)| head)
            .collect();
        if mirrors.is_empty() {
            return;
        }
        let scene = Rc::new(SourceScene::new(scene, frame));
        for head in mirrors {
            if let Some(mirror) = self.heads.get_mut(head).and_then(|h| h.mirror.as_mut()) {
                mirror.hand_over(Rc::clone(&scene));
                self.damage_head(head);
            }
        }
    }

    /// Asks each mirror that is on for a frame when what shows around its image changed (the
    /// session's lock, the capture indicator), and its source for a scene when it has no image
    /// of the color it shows. The state is told what each shows.
    pub(super) fn follow_mirrors(&mut self) {
        if !self.session.is_active() || self.recovery.blocks_rendering() {
            return;
        }
        let around = self.around_mirrors();
        let mirrors: Vec<HeadId> = self.heads.lit_mirrors().map(|(head, _)| head).collect();
        for head in mirrors {
            let Some(h) = self.heads.get_mut(head) else {
                continue;
            };
            let target = h.output.adapt_target();
            let (id, connector, frame) = (h.id, h.name.clone(), *h.output.frame());
            let Some(mirror) = &mut h.mirror else {
                continue;
            };
            let shown = mirror.source();
            let behind = mirror.is_behind(around);
            let source = mirror.ask_source(|image| image.is_for(target));
            let view = (shown.and_then(|head| self.heads.get(head))).map(|h| MirrorView {
                connector,
                source: h.id,
                frame,
                lit: true,
            });
            self.runtime.state_mut().mirror_shows(id, view);
            if behind {
                self.damage_head(head);
            }
            if let Some(source) = source {
                self.damage_head(source);
            }
        }
    }

    fn around_mirrors(&self) -> Around {
        let state = self.runtime.state();
        Around {
            locked: state.session_locked(),
            indicator: state.capture_indicator_shown(),
        }
    }

    /// Asks `head`'s clock for a frame.
    fn damage_head(&mut self, head: HeadId) {
        let now = self.runtime.now();
        if let Some(h) = self.heads.get_mut(head) {
            let decision = h.clock.handle(ClockEvent::Damage, now);
            self.apply(head, decision);
        }
    }

    /// Shows on each mirror what the head is shown as: the head it mirrors, and its frame
    /// (whose transform turns the image).
    pub(super) fn lay_out_mirrors(&mut self) {
        for (head, h) in self.heads.iter_mut() {
            let Some(shown) = self.shown.get(head).filter(|o| o.enabled) else {
                continue;
            };
            let Some(mirror) = &mut h.mirror else {
                continue;
            };
            if let Some(shows) = mirror_showing(shown.shows) {
                mirror.follow(shows.source());
            }
            let frame = match shown.frame() {
                Ok(frame) if frame != *h.output.frame() => frame,
                Ok(_) => continue,
                Err(e) => {
                    tracing::warn!(connector = %h.name, %e, "the mirror cannot be shown as wanted");
                    continue;
                }
            };
            match (self.runtime.renderer_mut()).create_output_scene(frame.mode_size()) {
                Ok(scene) => {
                    h.output
                        .reconfigure(frame, scene, InvalidateReason::Resized);
                    mirror.redraw();
                }
                Err(e) => {
                    tracing::error!(%e, "cannot create the output scene");
                    self.stop
                        .stop(Stop::Fatal(LaunchErrorKind::Renderer(e).into()));
                    return;
                }
            }
        }
    }

    /// A head that is wanted on and could not be lit has nothing to mirror: when these heads
    /// changed (one was refused, or lit again), the heads that would mirror them are configured
    /// for what they show then (`mirror_fallback`). If KMS refuses that too, they stay as they
    /// are until the heads are next configured, which asks it again (`fd_retry` does so while
    /// a head may light later), unless none would show the desktop (`last_lit`).
    pub(super) fn follow_unlit_sources(&mut self) {
        if !self.session.is_active() || self.stop.is_stopping() {
            return;
        }
        let unlit = self.desired.unlit_in(&self.shown).collect();
        if !self.wishes.cannot_light(unlit)
            || self.wanted(&self.wishes, &self.shown) == self.desired
        {
            return;
        }
        if let Err(e) = self.want(self.wishes.clone()) {
            tracing::warn!(%e, "the mirrors of an output that cannot be lit stay as they are");
            self.desired = self.wanted(&self.wishes, &self.shown);
            self.follow_heads_left_off(&e);
        }
        // A mirror KMS refused before is not tried again for its new role alone.
        self.light_what_can_be();
    }

    /// Tells, once, that no head that is on shows the desktop: each is black without the head
    /// it mirrors (`mirror_fallback = "black"`).
    pub(super) fn tell_no_desktop(&mut self) {
        let black = !self.heads.is_empty() && !self.shown.has_a_desktop();
        if black && !self.no_desktop {
            tracing::warn!(
                "no output shows the desktop: each connected one is black without the output it \
                 mirrors (mirror_fallback)"
            );
        }
        self.no_desktop = black;
    }

    /// Makes `change.output` (a connected head) mirror `change.source`, or none, and saves that
    /// when asked. Refused while the session is paused, for an output that cannot mirror that
    /// one, and when the backend refuses it.
    pub(super) fn change_mirror(&mut self, change: &MirrorChange) -> Result<(), OutputChangeError> {
        if !self.session.is_active() {
            return Err(OutputChangeError::Paused);
        }
        let monitor = self.monitor_of(&change.output)?;
        let source = (change.source.as_deref())
            .map(|source| self.monitor_of(source))
            .transpose()?;
        self.follow_driven_colors();
        let heads = self.configured.heads();
        let wishes = self.wishes.mirrored(&monitor, source.as_ref(), heads);
        if let Some(problem) = wishes.mirror_problem(&monitor, heads) {
            return Err(OutputChangeError::Mirror {
                output: change.output.clone(),
                problem,
            });
        }
        let refused = self.want_changed(wishes)?;
        if !refused.is_empty() {
            return Err(OutputChangeError::StepsRefused(refused));
        }
        tracing::info!(
            output = %change.output,
            source = change.source.as_deref().unwrap_or("none"),
            save = change.save,
            "what the output mirrors changed"
        );
        if change.save {
            self.wishes
                .save(&monitor, self.configured.heads())
                .map_err(OutputChangeError::NotSaved)?;
        }
        Ok(())
    }
}

pub(super) const NOT_COMPOSED: &str = "the image a mirror shows could not be composed";
