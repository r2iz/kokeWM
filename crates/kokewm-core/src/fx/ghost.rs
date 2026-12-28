// SPDX-License-Identifier: GPL-3.0-or-later
//! Closed windows' ghosts (m4-plan 3 の 37, 4.4; ADR-006 decision 6 and its M4 addendum on
//! the release of ghosts): a window that closes is drawn on, from an image of its last
//! contents, as it animates out. It goes on from where its window was drawn, as large and as
//! squeezed as it was, on every output it comes to ([`course`]); a policy's own effect does so
//! in what it moves by the built-ins' channels.
//!
//! fx holds the image (`G`, a handle the app gives it: the renderer's snapshot, which holds
//! no GPU object) and nothing else of the GPU. Two things end apart:
//!
//! - **The image** goes when the ghost ends: as the simulation reaches the end of its
//!   transition (not kept a while past it as a window's transition is: the simulation
//!   advances only with frames and changes, so on a quiet desktop a ghost kept past its end
//!   would hold its image until some later frame; the ghost is invisible there anyway), a
//!   jump of the simulation, or at once ([`Fx::end_ghosts`]: the session locked, the device
//!   lost; [`Fx::lose_images`]: the renderer dropped the image's copy). The renderer reuses
//!   the image only once the last submission that sampled it completed.
//! - **What an output shows of it** goes with that output's next frame: an output whose
//!   latest frame drew a ghost keeps its footprint, which the ghost leaves behind when it
//!   ends, and needs the frame that erases it ([`Fx::needs_frame`]). An output that is off,
//!   gone or redrawn whole waits for none ([`Fx::output_cleared`]).

use std::collections::BTreeMap;

use koke_anim::Anim;
use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_ir::Solver;
use koke_time::MonoTime;

use super::cpu_watch::WatchKind;
use super::declared::{Evaluated, Run};
use super::look::Look;
use super::slide::moved;
use super::{CpuMeter, EffectShare, Fx, Instead, Place, SurfaceKey, TransitionChoice, VisualState};
use crate::input::OutputId;
use crate::wm::turn::WindowTurn;
use crate::wm::{Desk, WindowId};
use course::{Course, Stop};

mod course;
#[cfg(test)]
mod tests;

/// Names a ghost from its window's close until its image comes ([`Fx::give_ghost_image`]).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct GhostId(u64);

/// Where a ghost is drawn among the scene's layers.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum GhostPlace {
    /// A closed window's: among the windows.
    Window,
    /// A surface that is no window (an overlay panel's: m4-plan E4): among the overlay panels.
    Surface,
}

/// A closed window (or a surface) drawn on as it animates out.
#[derive(Debug)]
pub(super) struct Ghost<G> {
    id: GhostId,
    place: GhostPlace,
    /// The outputs that may draw it: those the window could be on.
    desk: Desk,
    /// Its last contents; `None` until the app gives it.
    image: Option<G>,
    left: LeftBy,
    motion: GhostMotion,
    /// Where each output's latest frame drew it.
    footprint: BTreeMap<OutputId, Rect<f64, GlobalLogical>>,
    /// Where it goes until its end, once an output that does not draw it asked.
    course: Option<Course>,
}

/// What a closed window left its ghost, which stays as it animates out.
#[derive(Copy, Clone, Debug)]
struct LeftBy {
    /// The window's frame where it rested when it closed: what the transition moves.
    frame: Rect<f64, GlobalLogical>,
    /// What the image covers at rest, mapped as the frame is.
    area: Rect<f64, GlobalLogical>,
    /// Multiplies the look's alpha: the window's standing alpha when it closed (its own
    /// opacity, its alpha in place), which its look never held.
    alpha: f64,
    /// How the user had turned the window when it closed (wrot): its look is laid over it, as a
    /// live window's is.
    turn: WindowTurn,
}

/// A ghost's image as a look of its window's frame draws it.
struct Laid {
    /// Where, but for the `look`.
    drawn: Rect<f64, GlobalLogical>,
    alpha: f64,
    look: Option<GhostLook>,
    /// Its turn in its plane, in radians.
    rotation: f64,
}

impl LeftBy {
    /// The image as `visual`, a look of the frame before the user's turn of it, draws it.
    fn laid(&self, visual: VisualState) -> Laid {
        let mut visual = visual;
        if self.turn != WindowTurn::default() {
            visual = visual.turned_by(self.turn);
        }
        visual.alpha *= self.alpha;
        Laid {
            drawn: mapped(self.area, self.frame, visual.drawn),
            alpha: visual.alpha,
            rotation: visual.rotation,
            look: (!visual.is_upright()).then_some(GhostLook {
                visual,
                area: self.area,
            }),
        }
    }
}

impl Laid {
    /// The bounds of what it draws; `None` where it is drawn nowhere.
    fn reach(&self) -> Option<Rect<f64, GlobalLogical>> {
        self.look
            .as_ref()
            .map_or(Some(self.drawn), GhostLook::reach)
    }

    /// The same, as a stop of the ghost's course.
    fn stop(&self) -> Stop {
        let round = (self.look.as_ref())
            .is_none_or(|look| look.visual.tilt.is_flat() && look.visual.squeeze.is_none());
        Stop {
            within: self.reach(),
            rotation: self.rotation,
            arm: round.then(|| self.arm()),
        }
    }

    /// How far its furthest corner lies from the middle of its window's frame, which it turns
    /// about.
    fn arm(&self) -> f64 {
        let Some(look) = &self.look else {
            return 0.0;
        };
        let frame = look.visual.drawn;
        let across = |x: f64| (x - (frame.left() + frame.right()) / 2.0).abs();
        let down = |y: f64| (y - (frame.top() + frame.bottom()) / 2.0).abs();
        let w = across(self.drawn.left()).max(across(self.drawn.right()));
        let h = down(self.drawn.top()).max(down(self.drawn.bottom()));
        w.hypot(h)
    }
}

/// How a ghost animates out.
#[derive(Debug)]
pub(super) enum GhostMotion {
    /// A built-in look; `end` is `None` past the end of time. What squeezed the window as it
    /// closed goes on, `into` what it squeezed it into.
    Built {
        look: Box<Anim<Look>>,
        into: Option<Rect<f64, GlobalLogical>>,
        end: Option<MonoTime>,
    },
    /// A declared close effect (m7-plan 4.4's closing commit): it runs what the close started
    /// with, whatever is declared after it; the run keeps its latest look, drawn on the frame
    /// of target `evaluated_at` (`waited`: past the frame's share, that frame drew the look
    /// before it, and the next evaluates).
    Declared {
        run: Box<Run>,
        evaluated_at: Option<MonoTime>,
        waited: bool,
    },
}

impl GhostMotion {
    /// The look of the window's frame, which rested at `frame`, that a frame for `target` draws:
    /// a declared effect's as the frame evaluated it. `None`: nothing.
    fn drawn_at(&self, target: MonoTime, frame: Rect<f64, GlobalLogical>) -> Option<VisualState> {
        match self {
            Self::Built { look, into, .. } => {
                (!look.is_done(target)).then(|| look.sample(target).visual(frame, *into))
            }
            Self::Declared {
                run, evaluated_at, ..
            } => match run.last() {
                Some(Evaluated::Look(visual)) if *evaluated_at == Some(target) => {
                    Some(a_ghosts(run, visual.clone()))
                }
                _ => None,
            },
        }
    }

    /// The same at any time `t`, a declared effect evaluated for it.
    fn look_at(
        &self,
        t: MonoTime,
        frame: Rect<f64, GlobalLogical>,
        solver: &mut Solver,
    ) -> Option<VisualState> {
        match self {
            Self::Built { .. } => self.drawn_at(t, frame),
            Self::Declared { run, .. } => match run.evaluate(frame, t, solver) {
                Evaluated::Look(visual) => Some(a_ghosts(run, visual)),
                Evaluated::Done | Evaluated::Broken => None,
            },
        }
    }

    /// Whether it ended at `now`.
    fn is_over(&self, now: MonoTime) -> bool {
        match self {
            Self::Built { end, .. } => end.is_some_and(|end| now >= end),
            Self::Declared { run, .. } => run.is_done(now),
        }
    }
}

/// What `run`, a declared close effect, does to a ghost of the look `visual` it gives: a policy's
/// own all of it; the default package's, as the built-ins, moves, scales and fades it alone, and
/// goes on with the squeeze its window closed in.
fn a_ghosts(run: &Run, visual: VisualState) -> VisualState {
    if run.effect().shapes_ghosts() {
        return visual;
    }
    VisualState {
        drawn: visual.drawn,
        alpha: visual.alpha,
        squeeze: visual.squeeze.filter(|_| run.goes_on_squeezed()),
        ..VisualState::identity(visual.rest)
    }
}

impl<G> Ghost<G> {
    /// Whether it runs a declared close effect (tests only).
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(super) fn is_declared(&self) -> bool {
        matches!(self.motion, GhostMotion::Declared { .. })
    }

    /// The declared close effect it runs, if it runs one.
    pub(super) fn declared_run(&self) -> Option<&Run> {
        match &self.motion {
            GhostMotion::Declared { run, .. } => Some(run),
            GhostMotion::Built { .. } => None,
        }
    }

    /// Whether its transition ended at the simulation's `now`.
    pub(super) fn is_over(&self, now: MonoTime) -> bool {
        self.motion.is_over(now)
    }

    /// Whether it runs revision `revision` of declared effect `id`.
    pub(super) fn runs(&self, id: u32, revision: u64) -> bool {
        matches!(&self.motion, GhostMotion::Declared { run, .. }
            if run.effect().id == id && run.effect().revision == revision)
    }
}

/// How a ghost is drawn beyond moved, scaled and faded: bent, turned, or by a user's shader, as
/// a live window is. A policy's own close effect does so, and the turn its window closed at.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GhostLook {
    /// The closed window's look, its alpha the ghost's; its shader is not resolved for the
    /// frame yet.
    pub(crate) visual: VisualState,
    /// What the ghost's image covers while the window's frame rests at `visual.rest`.
    pub(crate) area: Rect<f64, GlobalLogical>,
}

impl GhostLook {
    /// The look as a frame draws it, once the app resolved its shader: without a shader that has
    /// no pipeline, or a mesh's while nothing squeezes the ghost (it draws on no mesh then);
    /// `None` if nothing is left but a move, a scale and a fade.
    pub(crate) fn resolved(mut self) -> Option<Self> {
        let on_a_mesh = self.visual.squeeze.is_some();
        self.visual.shader = self.visual.shader.filter(|shader| {
            shader
                .drawn
                .is_some_and(|d| on_a_mesh || d.pipeline.vertex != koke_render::UserVertex::Mesh)
        });
        (!self.visual.is_upright()).then_some(self)
    }

    /// The bounds of where the ghost's image is drawn: on the mesh that bends its window's frame,
    /// or on the window's plane. `None` where it is drawn nowhere.
    fn reach(&self) -> Option<Rect<f64, GlobalLogical>> {
        let Self { visual, area } = self;
        if visual.squeeze.is_some() {
            return visual.on_the_mesh(*area);
        }
        Some(visual.projection().project(*area).ok()?.bounds())
    }
}

/// A ghost as one output's frame draws it.
#[derive(Debug)]
pub(crate) struct DrawnGhost<'a, G> {
    pub(crate) image: &'a G,
    pub(crate) place: GhostPlace,
    /// Where its image is drawn without its `look`.
    pub(crate) drawn: Rect<f64, GlobalLogical>,
    /// In (0, 1].
    pub(crate) alpha: f64,
    /// What its close effect and its window's turn do beyond that; `None`: nothing.
    pub(crate) look: Option<GhostLook>,
}

impl<G> Fx<G> {
    /// Window `id` of `desk`, whose frame rested at `frame`, closed at `now`: as `choice` says, it is
    /// drawn on as a ghost of its last contents (an image of `area`) that animates out,
    /// going on from the motion of a transition it was in, at the alpha its opacity and its
    /// alpha in place gave it then, where its crossfade and a slide under way drew it then (it
    /// slides and moves no more: `placed_at`), turned as the user had it. `None` if it closes at
    /// once.
    /// Either way fx draws nothing more of the window itself. The ghost draws nothing until
    /// it has its image. A declared close effect starts now and runs on whatever is declared
    /// after it; one fx does not have, or not for a close, takes what the choice says
    /// without it (the built-in the closing commit froze beside it).
    pub(crate) fn close(
        &mut self,
        id: WindowId,
        desk: Desk,
        frame: Rect<f64, GlobalLogical>,
        area: Rect<f64, GlobalLogical>,
        choice: &TransitionChoice,
        now: MonoTime,
    ) -> Option<GhostId> {
        let now = self.change(now);
        let (alpha, turn) = (self.standing_alpha(id), self.window_turn(id));
        let (frame, area) = self.placed_at(id, frame, area, now);
        // A declared close effect runs about where the ghost is drawn (its REST).
        let placed;
        let choice = match choice {
            TransitionChoice::Declared(declared)
                if declared.context.as_ref().is_some_and(|c| c.rest != frame) =>
            {
                let mut declared = declared.clone();
                if let Some(context) = declared.context.as_deref_mut() {
                    context.rest = frame;
                }
                placed = TransitionChoice::Declared(declared);
                &placed
            }
            _ => choice,
        };
        let motion = self.ghost_motion(id, choice, now);
        self.slides.forget(id);
        self.crossfades.forget(id);
        self.transitions.remove(&id);
        self.placed.retain(|&(placed, _), _| placed != id);
        self.meshes.forget(id);
        let left = LeftBy {
            frame,
            area,
            alpha,
            turn,
        };
        Some(self.add_ghost(GhostPlace::Window, desk, left, motion?))
    }

    /// How window `id`'s ghost animates out as `choice` says from `now`, going on from the
    /// window's transition; `None`: at once.
    fn ghost_motion(
        &mut self,
        id: WindowId,
        choice: &TransitionChoice,
        now: MonoTime,
    ) -> Option<GhostMotion> {
        let spec = match choice {
            TransitionChoice::AtOnce => return None,
            TransitionChoice::Animate(spec) => spec,
            TransitionChoice::Declared(declared) => {
                return match self.start_declared(id, declared, now) {
                    Ok(run) => Some(GhostMotion::Declared {
                        run: Box::new(run),
                        evaluated_at: None,
                        waited: false,
                    }),
                    Err(Instead::Otherwise) => self.ghost_motion(id, &declared.otherwise, now),
                    Err(Instead::AtOnce) => None,
                };
            }
        };
        let hidden = Look::hidden(spec);
        let (duration, curve) = (spec.duration, spec.curve.clone());
        let going_on = self.transitions.get(&id).and_then(|t| t.motion_at(now));
        // A ghost closes from where its window was drawn, and that is on the way into what
        // squeezed the window, whatever the close names.
        let into = going_on.as_ref().and_then(|going_on| going_on.into);
        let look = match going_on {
            Some(going_on) => Anim::continuing(
                going_on.look,
                going_on.velocity,
                hidden,
                now,
                duration,
                curve,
            ),
            None => Anim::new(Look::IDENTITY, hidden, now, duration, curve),
        };
        Some(GhostMotion::Built {
            look: Box::new(look),
            into,
            end: now.checked_add(duration),
        })
    }

    /// Where window `id`'s frame, resting at `frame`, and what covers `area` around it are
    /// drawn at `now` apart from its look: on its crossfade's way (scaled with it), slid with
    /// its group. A ghost starts there (CP-M4-3 Q3-3, CP-M4-4 R2-4).
    fn placed_at(
        &self,
        id: WindowId,
        frame: Rect<f64, GlobalLogical>,
        area: Rect<f64, GlobalLogical>,
        now: MonoTime,
    ) -> (Rect<f64, GlobalLogical>, Rect<f64, GlobalLogical>) {
        let drawn = self
            .crossfades
            .sample(id, frame, now)
            .map_or(frame, |(drawn, _)| drawn);
        let mut placed = VisualState::identity(frame);
        placed.drawn = drawn;
        self.place_declared(id, Place::Crossfade, frame, now, &mut placed);
        let drawn = match self.slides.offset(id, now) {
            Some((offset, _)) => moved(placed.drawn, offset),
            None => placed.drawn,
        };
        placed.drawn = drawn;
        // The default package's crossfade and slide under way place it as the built-ins do.
        self.place_declared(id, Place::Slide, frame, now, &mut placed);
        (placed.drawn, mapped(area, frame, placed.drawn))
    }

    /// Surface `key` (an overlay panel) of `desk`, which covered `area`, unmapped at `now`: as `choice`
    /// says, it is drawn on as a ghost of its last contents that fades out (whatever the
    /// transition's effect: m4-plan E4), going on from its fade in. `None` if it goes at once.
    pub(crate) fn fade_out(
        &mut self,
        key: SurfaceKey,
        desk: Desk,
        area: Rect<f64, GlobalLogical>,
        choice: &TransitionChoice,
        now: MonoTime,
    ) -> Option<GhostId> {
        let now = self.change(now);
        let alpha = self
            .fades
            .remove(&key)
            .map_or(1.0, |fade| fade.alpha.sample(now).clamp(0.0, 1.0));
        let TransitionChoice::Animate(spec) = choice else {
            return None;
        };
        let (duration, curve) = (spec.duration, spec.curve.clone());
        let look = Anim::new(Look::faded(alpha), Look::faded(0.0), now, duration, curve);
        let motion = GhostMotion::Built {
            look: Box::new(look),
            into: None,
            end: now.checked_add(duration),
        };
        let left = LeftBy {
            frame: area,
            area,
            alpha: 1.0,
            turn: WindowTurn::default(),
        };
        Some(self.add_ghost(GhostPlace::Surface, desk, left, motion))
    }

    /// A new ghost of what closed on `desk` and `left` it that, waiting for its image.
    fn add_ghost(
        &mut self,
        place: GhostPlace,
        desk: Desk,
        left: LeftBy,
        motion: GhostMotion,
    ) -> GhostId {
        let ghost = GhostId(self.next_ghost);
        self.next_ghost += 1;
        self.ghosts.push(Ghost {
            id: ghost,
            place,
            desk,
            image: None,
            left,
            motion,
            footprint: BTreeMap::new(),
            course: None,
        });
        ghost
    }

    /// Whether ghost `ghost` is still drawn on (with its image or waiting for it).
    pub(crate) fn has_ghost(&self, ghost: GhostId) -> bool {
        self.ghosts.iter().any(|g| g.id == ghost)
    }

    /// The image of `ghost`'s window's last contents, or `None` if none could be made, which
    /// ends the ghost. Nothing for a ghost that already ended.
    pub(crate) fn give_ghost_image(&mut self, ghost: GhostId, image: Option<G>) {
        let Some(at) = self.ghosts.iter().position(|g| g.id == ghost) else {
            return;
        };
        match image {
            Some(image) => self.ghosts[at].image = Some(image),
            None => {
                let gone = self.ghosts.remove(at);
                self.leave(gone);
            }
        }
    }

    /// The ghosts of `desk` that `output`'s frame (whose logical area is `area`) draws at `target`,
    /// front to back (the latest closed in front), after [`Fx::begin_frame`]. A ghost drawn
    /// makes the output need another frame, and so does one that has yet to come to it, as a
    /// live window does ([`Fx::awaits`]).
    pub(crate) fn ghosts(
        &mut self,
        output: OutputId,
        desk: Desk,
        area: &Rect<f64, GlobalLogical>,
        target: MonoTime,
    ) -> Vec<DrawnGhost<'_, G>> {
        self.evaluate_declared_ghosts(target);
        let mut looks = Lookahead {
            solver: self.solver.get_mut(),
            share: self.share.get_mut(),
            cpu: &*self.cpu,
        };
        let mut drawn = Vec::new();
        let mut awaited = false;
        for ghost in self.ghosts.iter_mut().rev().filter(|g| g.desk == desk) {
            let laid = ghost.motion.drawn_at(target, ghost.left.frame);
            let laid = laid.map(|visual| ghost.left.laid(visual));
            let shown = laid.filter(|laid| laid.alpha > 0.0).and_then(|laid| {
                let reach = laid.reach().filter(|reach| reach.intersects(area))?;
                Some((laid, reach))
            });
            if ghost.image.is_none() || shown.is_none() {
                ghost.footprint.remove(&output);
                awaited |= ghost.image.is_some() && ghost.comes_to(area, target, &mut looks);
                continue;
            }
            if let Some((image, (laid, reach))) = ghost.image.as_ref().zip(shown) {
                ghost.footprint.insert(output, reach);
                drawn.push(DrawnGhost {
                    image,
                    place: ghost.place,
                    drawn: laid.drawn,
                    alpha: laid.alpha,
                    look: laid.look,
                });
            }
        }
        if awaited || !drawn.is_empty() {
            self.moving.insert(output);
        }
        drawn
    }

    /// Every ghost ends now (the session locked, the device lost): their images go, what
    /// the outputs show of them stays until each output's next frame.
    pub(crate) fn end_ghosts(&mut self) {
        for ghost in std::mem::take(&mut self.ghosts) {
            self.leave(ghost);
        }
    }

    /// The ghosts of `desk` end now: its output went.
    pub(crate) fn end_ghosts_of(&mut self, desk: Desk) {
        let (gone, kept) = std::mem::take(&mut self.ghosts)
            .into_iter()
            .partition(|g| g.desk == desk);
        self.ghosts = kept;
        for ghost in gone {
            self.leave(ghost);
        }
    }

    /// How many ghosts there are, with their images or waiting for them (tests only).
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn ghost_count(&self) -> usize {
        self.ghosts.len()
    }

    /// The images of the ghosts that have one.
    pub(crate) fn ghost_images(&self) -> impl Iterator<Item = &G> {
        self.ghosts.iter().filter_map(|g| g.image.as_ref())
    }

    /// Whether the ghost of a close that chose declared effect `effect` is bent on a mesh.
    pub(crate) fn bends_ghosts(&self, effect: u32) -> bool {
        self.declared
            .get(&effect)
            .is_some_and(|effect| effect.bends_ghosts())
    }

    /// The images of the ghosts that have one, to change what they hold beside them.
    pub(crate) fn ghost_images_mut(&mut self) -> impl Iterator<Item = &mut G> {
        self.ghosts.iter_mut().filter_map(|g| g.image.as_mut())
    }

    /// The images `lost` holds for show nothing known (the renderer dropped their copies:
    /// J-1037): their ghosts and crossfades end at once, as if the images could not be made.
    pub(crate) fn lose_images(&mut self, lost: impl Fn(&G) -> bool) {
        let (gone, kept) = std::mem::take(&mut self.ghosts)
            .into_iter()
            .partition(|g| g.image.as_ref().is_some_and(&lost));
        self.ghosts = kept;
        for ghost in gone {
            self.leave(ghost);
        }
        let ended = self.crossfades.declared_losing(Some(&lost));
        self.crossfades.lose(&lost);
        self.end_declared_states(ended);
    }

    /// Every image fx holds goes now (the session locked, the device lost): the ghosts and
    /// the crossfades end (see [`Fx::end_ghosts`]).
    pub(crate) fn end_images(&mut self) {
        self.end_ghosts();
        let ended = self.crossfades.declared_losing(None);
        self.crossfades.clear();
        self.end_declared_states(ended);
    }

    /// `output` shows nothing of what fx drew (it is off or gone, or its next frame is drawn
    /// whole): it needs no frame for the ghosts it showed, nor for what moved there.
    pub(crate) fn output_cleared(&mut self, output: OutputId) {
        self.leftovers.remove(&output);
        self.moving.remove(&output);
        for ghost in &mut self.ghosts {
            ghost.footprint.remove(&output);
        }
    }

    /// The declared close effects of the ghosts that have their images give their looks at
    /// `target` (once a target, whichever output asks first): counted in the frame's share
    /// and by the CPU watch; past the share, under the windows' cut-off (J-6180).
    fn evaluate_declared_ghosts(&mut self, target: MonoTime) {
        let solver = self.solver.get_mut();
        let share = self.share.get_mut();
        for ghost in self.ghosts.iter_mut().filter(|g| g.image.is_some()) {
            let GhostMotion::Declared {
                run,
                evaluated_at,
                waited,
            } = &mut ghost.motion
            else {
                continue;
            };
            if *evaluated_at == Some(target) {
                continue;
            }
            // Past the frame's share, a ghost with a look draws it (none twice running), as a
            // window does (J-6180).
            if share.spent >= WatchKind::Effect.share() && run.last().is_some() && !*waited {
                *waited = true;
                *evaluated_at = Some(target);
                continue;
            }
            *waited = false;
            let before = self.cpu.taken();
            let evaluated = run.evaluate(ghost.left.frame, target, solver);
            share.charge(run.effect(), self.cpu.taken().saturating_sub(before));
            run.keep(evaluated);
            *evaluated_at = Some(target);
        }
    }

    /// The ghosts that run revision `revision` of declared effect `id` end now (the CPU watch
    /// stopped it).
    pub(super) fn end_ghosts_running(&mut self, id: u32, revision: u64) {
        let (gone, kept) = std::mem::take(&mut self.ghosts)
            .into_iter()
            .partition(|g| g.runs(id, revision));
        self.ghosts = kept;
        for ghost in gone {
            self.leave(ghost);
        }
    }

    /// The ghosts over at the simulation's `now` end.
    pub(super) fn end_ghosts_over(&mut self, now: MonoTime) {
        let (over, kept) = std::mem::take(&mut self.ghosts)
            .into_iter()
            .partition(|g| g.is_over(now));
        self.ghosts = kept;
        for ghost in over {
            self.leave(ghost);
        }
    }

    /// `ghost` ended: its image goes, its footprints stay until their outputs' next frames.
    fn leave(&mut self, ghost: Ghost<G>) {
        for (output, at) in ghost.footprint {
            self.leftovers.entry(output).or_default().push(at);
        }
    }
}

/// What evaluates the looks of declared close effects ahead of their frames, in the share of the
/// frame that asks.
struct Lookahead<'a> {
    solver: &'a mut Solver,
    share: &'a mut EffectShare,
    cpu: &'a dyn CpuMeter,
}

impl<G> Ghost<G> {
    /// Whether it comes to `area`, where it is not drawn at `from`, before its end: told by its
    /// course, which the first to ask has worked out. While the frame's share is spent, it may.
    fn comes_to(
        &mut self,
        area: &Rect<f64, GlobalLogical>,
        from: MonoTime,
        looks: &mut Lookahead<'_>,
    ) -> bool {
        if self.left.alpha <= 0.0 || self.motion.is_over(from) {
            return false;
        }
        if self.course.is_none() {
            let declared = matches!(self.motion, GhostMotion::Declared { .. });
            if declared && looks.share.spent >= WatchKind::Effect.share() {
                return true;
            }
            self.course = Some(self.course_from(from, looks));
        }
        (self.course.as_ref()).is_some_and(|course| course.comes_to(area, from))
    }

    fn course_from(&self, from: MonoTime, looks: &mut Lookahead<'_>) -> Course {
        let Self { left, motion, .. } = self;
        Course::of(
            from,
            |t| motion.is_over(t),
            |t| {
                let before = looks.cpu.taken();
                let visual = motion.look_at(t, left.frame, looks.solver);
                if let GhostMotion::Declared { run, .. } = motion {
                    let spent = looks.cpu.taken().saturating_sub(before);
                    looks.share.charge(run.effect(), spent);
                }
                visual.map_or(Stop::NOWHERE, |visual| left.laid(visual).stop())
            },
        )
    }
}

/// `area` as `rest` maps to `drawn`: scaled and moved alike.
fn mapped(
    area: Rect<f64, GlobalLogical>,
    rest: Rect<f64, GlobalLogical>,
    drawn: Rect<f64, GlobalLogical>,
) -> Rect<f64, GlobalLogical> {
    let ratio = |d: f64, r: f64| if r > 0.0 { d / r } else { 1.0 };
    let (sx, sy) = (
        ratio(drawn.width(), rest.width()),
        ratio(drawn.height(), rest.height()),
    );
    let origin = Point::new(
        drawn.left() + (area.left() - rest.left()) * sx,
        drawn.top() + (area.top() - rest.top()) * sy,
    );
    Size::new(area.width() * sx, area.height() * sy)
        .and_then(|size| Rect::new(origin, size))
        .unwrap_or(area)
}
