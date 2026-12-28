// SPDX-License-Identifier: GPL-3.0-or-later
//! The overlays the policy shows for a time (ADR-047): the volume as it changes, say. Each is a
//! small UI tree drawn above everything of one output, on its scanout alone, that takes no
//! input and goes by itself.
//!
//! | When | What |
//! |---|---|
//! | the policy shows one ([`State::show_overlays`]) | dropped if the session is locked or its output is not lit; else checked (`koke_policy::overlay`) and kept to be laid out; one shown already stays as long as the new one is to |
//! | once a loop ([`State::run_overlays`]) | the new ones are laid out, and shown once their texts are measured ([`PATIENCE`] at most: until then the overlay shows what it showed); those whose time is over, whose output went, and all while the session is locked go |
//! | an output's frame ([`State::overlays_on`], [`State::overlay_pieces`]) | what it shows of them at its target time; [`layer`] draws them |
//! | the policy is handed over to FloatingPolicy ([`State::clear_overlays`]) | all go at once |
//!
//! They survive their host (its restart, a hot reload) for the time they have left. Nothing of
//! them is a declaration kokeWM keeps. An overlay asks for frames while it comes, goes or
//! moves, and for none while it rests ([`State::overlays_move`], [`State::overlays_deadline`]).
//!
//! To the draw path (`app::ui::paint`) and to its own [`Playback`] an overlay is a decoration
//! of a window that is none: it goes by a [`WindowId`] of an index no window has.

pub(super) mod layer;
mod place;
mod span;
#[cfg(all(test, feature = "testkit"))]
mod tests;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use koke_geom::{Point as GeomPoint, Scale120};
use koke_policy::contract::ui::{UiDecoration, UiVec2};
use koke_policy::contract::{
    Overlay, OverlayAnchor, OverlayId, PolicyOutputId, RefusedDeclaration, ShowOverlay,
};
use koke_policy::overlay::{
    self, CheckedOverlay, MAX_OVERLAYS, MAX_PER_BATCH, OverlayChange, OverlayRefusal,
};
use koke_policy::ui::limits::MAX_OVERLAY_NODES;
use koke_resource::census::Tracked;
use koke_time::{Clock, MonoTime};
use koke_ui::{
    Animator, Combination, LayoutInput, PointerState, Selection, TextMeasure, Tree, WindowFacts,
    WindowSize, layout,
};
use smithay::utils::{Physical, Point};

use super::State;
use super::census_keys::OSD_OVERLAYS;
use super::policy::images::ImagePins;
use super::ui::budget::Holding;
use super::ui::paint::decorations::{MadePieces, UiShows};
use super::ui::playback::{PlayLimits, Playback};
use super::ui::revision::UiSceneRevision;
use super::ui::text_cache::{TextViewer, UiTextureStore};
use crate::elements::ui::{UiOps, UiPlace};
use crate::input::OutputId;
use crate::vk_smithay::texture::VkTexture;
use crate::wm::WindowId;
use span::Span;

/// How long an overlay shown waits for its texts' measures and its images: past it, it shows
/// what it can.
const PATIENCE: Duration = Duration::from_millis(100);

/// What of the overlays moves at once: far more than their few nodes can ask for.
const MOTION: PlayLimits = PlayLimits {
    motions: 1024,
    tracks: 1024,
    bindings: 0,
};

/// What the nodes an overlay no longer has may hold as they fade.
const FADING: Holding = Holding {
    nodes: 4 * MAX_OVERLAY_NODES,
    regions: 4 * MAX_OVERLAY_NODES,
};

/// The overlays shown, those shown first behind.
#[derive(Debug)]
pub(super) struct Osd {
    overlays: Vec<Shown>,
    motion: Playback,
    /// How many runs of overlays there were (each has a name of its own).
    runs: u32,
}

impl Default for Osd {
    fn default() -> Self {
        Self {
            overlays: Vec::new(),
            motion: Playback::new(MOTION),
            runs: 0,
        }
    }
}

/// An overlay, from its first showing until it is gone.
#[derive(Debug)]
struct Shown {
    id: OverlayId,
    /// The name it goes by in the draw path.
    key: WindowId,
    /// What it draws; none before its texts are measured, or if the output it was on is gone.
    now: Option<Drawn>,
    /// What it is to draw once its texts are measured, and for how long if it draws nothing yet.
    next: Option<(Look, Duration)>,
    _counted: Tracked,
}

/// What an overlay draws.
#[derive(Debug)]
struct Drawn {
    look: Look,
    revision: UiSceneRevision,
    /// Since when it may lack something ([`Drawn::waits`]).
    since: MonoTime,
    span: Span,
    /// It was going when its output was last asked for a frame.
    going: bool,
    /// Something of it was not up when it was last drawn.
    incomplete: bool,
    /// The images of the nodes that fade out of it.
    _fading: Option<ImagePins>,
}

/// An overlay as the policy showed it.
#[derive(Debug)]
struct Look {
    tree: Arc<Tree>,
    /// Logical px.
    size: (u32, u32),
    output: OutputId,
    anchor: OverlayAnchor,
    margin: UiVec2,
    /// It is laid out (again) in the next loop.
    stale: bool,
    /// It is shown from then on, its texts measured or not.
    patience: MonoTime,
    _images: Option<ImagePins>,
}

impl Look {
    fn lay_out(&self, measure: &dyn TextMeasure) -> UiSceneRevision {
        let selection = Selection::new(&self.tree, Combination(0), &PointerState::default());
        let facts = WindowFacts::default();
        let size = WindowSize {
            width: self.size.0,
            height: self.size.1,
        };
        let laid = layout(&LayoutInput::new(
            &self.tree, &selection, &facts, size, measure,
        ));
        UiSceneRevision::new(Arc::clone(&self.tree), selection, laid, &facts)
    }
}

impl Shown {
    fn outputs(&self) -> impl Iterator<Item = OutputId> {
        let now = self.now.iter().map(|now| now.look.output);
        now.chain(self.next.iter().map(|(look, _)| look.output))
    }

    /// What of it is of an output that is `gone` goes at `t`. One that was to go to such an
    /// output from another fades there: the time it has now was for the output that is gone.
    fn leave(&mut self, gone: impl Fn(OutputId) -> bool, t: MonoTime) {
        self.now.take_if(|drawn| gone(drawn.look.output));
        let next = self.next.take_if(|(look, _)| gone(look.output));
        if let (Some(_), Some(drawn)) = (next, &mut self.now) {
            drawn.span.end(t);
        }
    }

    /// Whether nothing of it is left at `t`.
    fn is_over(&self, t: MonoTime) -> bool {
        match &self.now {
            Some(drawn) => drawn.span.is_over(t),
            None => self.next.is_none(),
        }
    }

    fn deadline(&self, now: MonoTime) -> Option<MonoTime> {
        let shown = self.now.as_ref().map(|shown| shown.span.next_change(now));
        let next = self.next.as_ref().map(|(look, _)| look.patience);
        shown.into_iter().chain(next).min()
    }
}

/// What an output's frame draws of an overlay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct OverlayOn {
    /// Its name in the draw path.
    pub(super) key: WindowId,
    /// Its top-left corner on the output.
    pub(super) at: Point<i32, Physical>,
    /// Its size, in logical px.
    pub(super) size: (u32, u32),
    pub(super) opacity: f32,
}

/// An overlay's pieces, as a frame has them.
struct Made {
    pieces: MadePieces<VkTexture>,
    /// They lack something that may be up soon: the overlay's last picture is shown instead.
    waits: bool,
}

impl State {
    /// The policy shows overlays, or lets them go, in their order in its batch. The refusals.
    pub(super) fn show_overlays(&mut self, changes: Vec<OverlayChange>) -> Vec<RefusedDeclaration> {
        let now = self.clock.now();
        let mut refused = Vec::new();
        for (place, OverlayChange { index, show }) in changes.into_iter().enumerate() {
            let ShowOverlay { id, overlay } = *show;
            let taken = match overlay {
                _ if place >= MAX_PER_BATCH => Err(OverlayRefusal::PastBatch),
                Some(overlay) => self.show_overlay(id, overlay, now),
                None => {
                    self.end_overlay(id, now);
                    Ok(())
                }
            };
            if let Err(why) = taken {
                tracing::debug!(%why, overlay = id.0, "refusing an overlay of the policy's");
                refused.push(why.told(index, id));
            }
        }
        refused
    }

    fn show_overlay(
        &mut self,
        id: OverlayId,
        overlay: Overlay,
        now: MonoTime,
    ) -> Result<(), OverlayRefusal> {
        if self.session_locked() {
            return Ok(());
        }
        let Some(output) = self.overlay_output(overlay.output) else {
            return Ok(());
        };
        let checked = overlay::check(overlay, self.policy.images())?;
        self.sweep_overlays(now);
        let place = self.osd.overlays.iter().position(|shown| shown.id == id);
        if place.is_none() && self.osd.overlays.len() >= MAX_OVERLAYS {
            return Err(OverlayRefusal::TooMany);
        }
        let time = checked.time;
        let tree = standalone(&checked).map_err(|e| OverlayRefusal::Layout(e.to_string()))?;
        let look = Look {
            _images: self.pin_policy_images(tree.image_keys().iter().map(Vec::as_slice)),
            tree: Arc::new(tree),
            size: checked.size,
            output,
            anchor: checked.anchor,
            margin: checked.margin,
            stale: true,
            patience: now.checked_add(PATIENCE).unwrap_or(now),
        };
        let place = place.unwrap_or_else(|| {
            self.osd.runs = self.osd.runs.wrapping_add(1);
            self.osd.overlays.push(Shown {
                id,
                key: WindowId::from_parts(u32::MAX, self.osd.runs),
                now: None,
                next: None,
                _counted: self.census.track(OSD_OVERLAYS),
            });
            self.osd.overlays.len() - 1
        });
        self.osd.overlays[place].show(look, time, now);
        Ok(())
    }

    /// The monitor an overlay shows on: the one the policy names, or the one the pointer is on,
    /// else the first; none that is not lit, and no virtual output, which no one here sees.
    fn overlay_output(&self, named: Option<PolicyOutputId>) -> Option<OutputId> {
        let lit = |id: &OutputId| {
            let output = self.outputs.get(*id);
            !self.outputs.is_staged(*id) && output.is_some_and(|o| o.lit && !o.is_virtual)
        };
        if let Some(PolicyOutputId(id)) = named {
            return Some(OutputId(id)).filter(lit);
        }
        self.pointer_output()
            .filter(lit)
            .or_else(|| self.outputs.iter().map(|(id, _)| id).find(lit))
    }

    fn end_overlay(&mut self, id: OverlayId, now: MonoTime) {
        if let Some(shown) = self.osd.overlays.iter_mut().find(|shown| shown.id == id) {
            shown.next = None;
            if let Some(drawn) = &mut shown.now {
                drawn.span.end(now);
            }
        }
    }

    /// Every overlay goes, at once.
    pub(super) fn clear_overlays(&mut self) {
        let gone = std::mem::take(&mut self.osd.overlays);
        self.overlays_gone(gone);
    }

    /// The overlays of which nothing is left at `now` go.
    fn sweep_overlays(&mut self, now: MonoTime) {
        let (gone, stay) = std::mem::take(&mut self.osd.overlays)
            .into_iter()
            .partition(|shown| shown.is_over(now));
        self.osd.overlays = stay;
        self.overlays_gone(gone);
    }

    fn overlays_gone(&mut self, gone: Vec<Shown>) {
        let mut outputs = BTreeSet::new();
        for shown in &gone {
            self.osd.motion.unmapped(shown.key);
            self.ui_paint.forget_window(shown.key);
            outputs.extend(shown.now.iter().map(|now| now.look.output));
        }
        self.redraw_scanout_of(outputs);
    }

    /// The texts were measured anew: the overlays are laid out again in the next
    /// [`Self::run_overlays`].
    pub(super) fn remeasure_overlays(&mut self) {
        for shown in &mut self.osd.overlays {
            let now = shown.now.iter_mut().map(|now| &mut now.look);
            for look in now.chain(shown.next.iter_mut().map(|(look, _)| look)) {
                look.stale = true;
            }
        }
    }

    /// Once a loop, before its frames (the table of [`self`]).
    pub(super) fn run_overlays(&mut self) {
        if self.osd.overlays.is_empty() {
            return;
        }
        if self.session_locked() {
            self.clear_overlays();
            return;
        }
        let now = self.clock.now();
        for shown in &mut self.osd.overlays {
            shown.leave(|id| self.outputs.get(id).is_none(), now);
        }
        self.sweep_overlays(now);
        self.lay_out_overlays(now);
        for key in self.osd.motion.settle(now) {
            self.publish_overlay(key, now);
        }
        let mut turned = BTreeSet::new();
        for drawn in (self.osd.overlays.iter_mut()).filter_map(|shown| shown.now.as_mut()) {
            let going = drawn.span.is_going(now);
            if std::mem::replace(&mut drawn.going, going) != going {
                turned.insert(drawn.look.output);
            }
        }
        self.redraw_scanout_of(turned);
    }

    fn lay_out_overlays(&mut self, now: MonoTime) {
        let mut redraw = BTreeSet::new();
        for place in 0..self.osd.overlays.len() {
            let shown = &mut self.osd.overlays[place];
            let Some(look) = shown.look_due(now) else {
                continue;
            };
            let out_of_patience = now >= look.patience;
            let measure = self.ui_paint.measure();
            let revision = look.lay_out(&measure);
            let estimated = measure.into_inexact();
            let measured = estimated.is_empty();
            self.ui_paint.estimated(estimated);
            if !measured && !out_of_patience {
                continue;
            }
            redraw.extend(shown.outputs());
            shown.draw(revision, now);
            let key = shown.key;
            self.publish_overlay(key, now);
        }
        self.redraw_scanout_of(redraw);
    }

    /// The draw path draws overlay `key` as it is now, with its nodes that fade out.
    fn publish_overlay(&mut self, key: WindowId, now: MonoTime) {
        let Some(place) = (self.osd.overlays.iter()).position(|shown| shown.key == key) else {
            return;
        };
        let Some(drawn) = &self.osd.overlays[place].now else {
            return;
        };
        let revision = &drawn.revision;
        if self.ui_paint.shown_revision(key).map(UiSceneRevision::id) != Some(revision.id()) {
            let motion = &mut self.osd.motion;
            motion.published_prepared(key, Some(revision), None, now, FADING);
        }
        let fading = self.osd.motion.fading(key, now);
        let fading: Vec<&UiSceneRevision> = fading.iter().map(|(left, _)| *left).collect();
        let images: BTreeSet<Vec<u8>> = (fading.iter())
            .flat_map(|left| left.tree().image_keys().iter().cloned())
            .collect();
        let shows = UiShows::Decoration(revision.clone());
        self.ui_paint.published_over(key, Some(shows), &fading);
        let pins = (!images.is_empty())
            .then(|| self.pin_policy_images(images.iter().map(Vec::as_slice)))
            .flatten();
        if let Some(drawn) = &mut self.osd.overlays[place].now {
            drawn._fading = pins;
        }
    }

    /// What output `id`'s frame for `target` draws of the overlays, front to back.
    pub(super) fn overlays_on(&self, id: OutputId, target: MonoTime) -> Vec<OverlayOn> {
        let Some(out) = self
            .output_frame(id)
            .filter(|_| !self.session_locked() && !self.outputs.is_staged(id))
        else {
            return Vec::new();
        };
        (self.osd.overlays.iter().rev())
            .filter_map(|shown| Some((shown.key, shown.now.as_ref()?)))
            .filter(|(_, drawn)| drawn.look.output == id && !drawn.span.is_over(target))
            .map(|(key, drawn)| OverlayOn {
                key,
                at: place::corner(&out, drawn.look.anchor, drawn.look.margin, drawn.look.size),
                size: drawn.look.size,
                opacity: drawn.span.opacity(target),
            })
            .collect()
    }

    /// The pieces of overlay `key`, its top-left corner at 0, as a frame of output `id` at
    /// `scale` draws them at `target`.
    fn overlay_pieces<S>(
        &mut self,
        key: WindowId,
        id: OutputId,
        scale: Scale120,
        target: MonoTime,
        store: &S,
    ) -> Option<Made>
    where
        S: UiTextureStore<Texture = VkTexture>,
    {
        let shown = (self.osd.overlays.iter_mut()).find(|shown| shown.key == key)?;
        let drawn = shown.now.as_mut()?;
        let motion = &self.osd.motion;
        let fading: Vec<(_, Box<dyn Animator + '_>)> = motion
            .fading(key, target)
            .into_iter()
            .map(|(left, fades)| (left, Box::new(fades) as Box<dyn Animator + '_>))
            .collect();
        let place = UiPlace {
            window: key,
            origin: GeomPoint::new(0.0, 0.0),
            scale,
        };
        let pieces = self.ui_paint.pieces_over_scene(
            key,
            &place,
            TextViewer::Output(id),
            store,
            self.policy.images_mut(),
            &mut UiOps::per_frame(),
            motion.scene(key, &drawn.revision, target),
            &fading,
            None,
            None,
            |_, _| None,
        )?;
        drawn.incomplete = pieces.unready > 0;
        let waits = drawn.waits(target);
        Some(Made { pieces, waits })
    }

    /// The names of the overlays in the draw path.
    pub(super) fn overlay_keys(&self) -> impl Iterator<Item = WindowId> {
        self.osd.overlays.iter().map(|shown| shown.key)
    }

    /// Whether overlay `key` is shown, or is to be.
    fn overlay_lives(&self, key: WindowId) -> bool {
        self.overlay_keys().any(|shown| shown == key)
    }

    /// Whether output `id`'s frame for `target` drew an overlay that is drawn otherwise in the
    /// next.
    pub(super) fn overlays_move(&self, id: OutputId, target: MonoTime) -> bool {
        (self.osd.overlays.iter())
            .filter_map(|shown| Some((shown.key, shown.now.as_ref()?)))
            .filter(|(_, drawn)| drawn.look.output == id)
            .any(|(key, drawn)| {
                drawn.span.moves(target)
                    || drawn.waits(target)
                    || !drawn.span.is_over(target) && self.osd.motion.moves(key, target)
            })
    }

    /// When an overlay next needs the loop.
    pub(super) fn overlays_deadline(&self) -> Option<MonoTime> {
        let now = self.clock.now();
        (self.osd.overlays.iter())
            .filter_map(|shown| shown.deadline(now))
            .min()
    }
}

impl Shown {
    /// It is to draw `look`, for `time` from now on.
    fn show(&mut self, look: Look, time: Duration, now: MonoTime) {
        let patience = match &self.next {
            Some((before, _)) => before.patience,
            None => look.patience,
        };
        self.next = Some((Look { patience, ..look }, time));
        if let Some(drawn) = &mut self.now {
            drawn.span.again(now, time);
        }
    }

    /// What of it is laid out at `now`, if anything: what it is to draw next, else what it
    /// draws.
    fn look_due(&mut self, now: MonoTime) -> Option<&mut Look> {
        let (look, waits) = match (&mut self.next, &mut self.now) {
            (Some((look, _)), _) => (look, true),
            (None, Some(drawn)) => (&mut drawn.look, false),
            (None, None) => return None,
        };
        let due = std::mem::take(&mut look.stale) || waits && now >= look.patience;
        due.then_some(look)
    }

    /// It draws `revision`, laid out of what it was to draw next, if anything, or drew.
    fn draw(&mut self, revision: UiSceneRevision, now: MonoTime) {
        match (self.next.take(), &mut self.now) {
            (Some((look, _)), Some(drawn)) => {
                drawn.look = look;
                drawn.revision = revision;
                // What it lacks holds its pictures back for one patience, however often it is
                // shown again meanwhile.
                if !drawn.incomplete {
                    drawn.since = now;
                }
            }
            (Some((look, time)), None) => {
                self.now = Some(Drawn {
                    look,
                    revision,
                    since: now,
                    span: Span::begin(now, time),
                    going: false,
                    incomplete: false,
                    _fading: None,
                });
            }
            (None, Some(drawn)) => drawn.revision = revision,
            (None, None) => {}
        }
    }
}

impl Drawn {
    /// Whether its last picture is still shown at `t` for want of something of this one.
    fn waits(&self, t: MonoTime) -> bool {
        self.incomplete && t.saturating_duration_since(self.since) < PATIENCE
    }
}

/// The tree of `overlay`, laid out alone: its root has its size.
fn standalone(overlay: &CheckedOverlay) -> Result<Tree, koke_ui::TreeError> {
    Tree::standalone(super::ui::convert::decoration(&UiDecoration {
        window_match: None,
        insets: None,
        root: overlay.tree.clone(),
        space: None,
        insets_cases: Vec::new(),
        default_package: false,
        rebuild_on: None,
    }))
}
