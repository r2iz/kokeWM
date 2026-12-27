// SPDX-License-Identifier: GPL-3.0-or-later
//! grid's crossfade (m4-plan E11; 3 の 8, 4.4; ADR-027 decision 3): a window the policy puts in
//! another place or size state with a crossfade is drawn from its old place to its new one,
//! its old contents (an image the app gives: `G`, the renderer's snapshot, taken when the
//! command applied, before the configure) fading into its new ones.
//!
//! Two steps, as ruling 3 の 8 has them: the command **seeds** the crossfade
//! ([`Fx::seed_crossfade`]: the old place, and the image once the app has it), which changes
//! nothing drawn; the window's transaction **starts** it when it lets the new place go
//! ([`Fx::start_crossfade`]: the window's commit of its new size, or the timeout). A seed no
//! transaction starts within [`PENDING_LIMIT`] goes: a safety net, as every command that
//! seeds one places the window (at once or at its transaction's release, a state the window
//! was in too), and a window that goes takes its seed with it ([`Fx::forget`]).
//!
//! A place that goes at once instead ([`Fx::place_at_once`]: no crossfade was chosen for it,
//! or it could not run) drops the seed that waits, and ends the crossfade on its way when the
//! window's transaction lets the place go, as a crossfade would start then (ADR-027 decision
//! 6; CP-M4-4 R2-2). The later places of one release (grid's slot from a maximize: the
//! restore, then the slot) neither start nor end one: the crossfade the first started goes on
//! to where the window rests.
//!
//! A crossfade that starts while another of its window is on its way goes on from it
//! (CP-M4-4 R2-5): the window is drawn from where it is, and the old contents half shown stay
//! half shown and fade on into the new ones (the image of the crossfade on its way, under its
//! name, at the mix it is at; the next seed's image, of the window as it showed at the
//! command, is not needed and goes, even when it comes after the start). A blend of the two as
//! one image would need a draw of its own.
//!
//! The user's move or resize of the window ends its crossfade as it starts
//! ([`Fx::end_crossfade`]): the window is drawn where it rests, under the pointer.
//!
//! A declared state effect (m7-plan 4.4's STATE; E4) goes through the same seam: the seed
//! holds the declared choice, and the start runs the effect with its old rectangle (`OLD_*`:
//! where the frame is drawn at the start) and its new rest: the default package's crossfade
//! beside the window's transition, as grid's crossfade is (J-6307), another one as the
//! window's transition. The effect draws the window and gives the mix (its `Crossfade`
//! output), and the crossfade keeps the old contents' image while fx holds the effect. One fx does not
//! have runs the built-in crossfade the choice says without it, if it says one. The effect
//! ends where grid's crossfade would: a place at once ends it with its transaction, the
//! user's move or resize as it starts, a built-in crossfade as it starts, and the end of its
//! image (one that could not be made, a lock, a device loss, a dropped copy) at once (the
//! window is at its rest at once). A declared state effect during another goes on from it as
//! grid's crossfade does (M8 R C4-1).
//!
//! The image goes as the crossfade ends: at its end (kept while a frame may still sample
//! before it, as a window's transition is), early when it could not be made or its copy was
//! dropped ([`Fx::lose_images`]), the session locked or the device was lost
//! ([`Fx::end_images`]), the window went, the simulation jumped, or the next crossfade of the
//! window started from a seed of its own.

use std::collections::BTreeMap;
use std::time::Duration;

use koke_anim::Anim;
use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_time::MonoTime;
use koke_timing::MAX_SIM_ADVANCE;

use super::{
    DeclaredChoice, EffectKind, Fx, Instead, Motion, Place, TransitionChoice, TransitionSpec,
};
use crate::wm::WindowId;

#[cfg(test)]
mod tests;

/// How long a seed waits for its window's transaction: longer than a transaction waits for
/// its windows (100 ms, `wm::txn`).
pub(crate) const PENDING_LIMIT: Duration = Duration::from_millis(500);

/// Names a crossfade from its seed until its image comes ([`Fx::give_crossfade_image`]).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct CrossfadeId(u64);

/// The crossfades of the windows: seeded, and running.
#[derive(Debug)]
pub(super) struct Crossfades<G> {
    seeds: BTreeMap<WindowId, Seed<G>>,
    /// The windows whose next release places them at once, ending their crossfades on
    /// their way, since when.
    at_once: BTreeMap<WindowId, MonoTime>,
    running: BTreeMap<WindowId, Running<G>>,
    next: u64,
}

impl<G> Default for Crossfades<G> {
    fn default() -> Self {
        Self {
            seeds: BTreeMap::new(),
            at_once: BTreeMap::new(),
            running: BTreeMap::new(),
            next: 0,
        }
    }
}

/// A crossfade that waits for its window's transaction.
#[derive(Debug)]
struct Seed<G> {
    id: CrossfadeId,
    image: Option<G>,
    /// The window's frame before the command.
    from: Rect<f64, GlobalLogical>,
    motion: SeedMotion,
    seeded_at: MonoTime,
}

/// How a seeded crossfade moves once it starts.
#[derive(Debug)]
enum SeedMotion {
    /// grid's crossfade.
    Built(TransitionSpec),
    /// A declared state effect, its start context to be completed at the start.
    Declared(DeclaredChoice),
}

/// A crossfade on its way.
#[derive(Debug)]
struct Running<G> {
    id: CrossfadeId,
    image: Option<G>,
    /// Where the window's frame is drawn at its start.
    from: Rect<f64, GlobalLogical>,
    /// Where it goes, as the start knew it (the next crossfade goes on from it).
    to: Rect<f64, GlobalLogical>,
    /// From 0 to 1: how far the frame moved; `None`: a declared effect moves it as the
    /// window's transition, and the crossfade only keeps the image.
    progress: Option<Anim<f64>>,
    /// When the declared state effect it keeps the image for took effect as the window's
    /// transition (`None`: grid's crossfade).
    declared: Option<MonoTime>,
    /// How much of the new contents shows at its start: 0, or the mix of the crossfade it
    /// went on from. The mix goes from it to 1 with the progress.
    mix_from: f64,
    /// When it ends; `None` past the end of time.
    end: Option<MonoTime>,
}

impl<G> Running<G> {
    /// The progress at `target`, if the crossfade has not ended there.
    fn at(&self, target: MonoTime) -> Option<f64> {
        let progress = self.progress.as_ref()?;
        (!progress.is_done(target)).then(|| progress.sample(target).clamp(0.0, 1.0))
    }

    /// How much of the new contents shows at `progress`.
    fn mix(&self, progress: f64) -> f64 {
        self.mix_from + (1.0 - self.mix_from) * progress
    }
}

impl<G> Crossfades<G> {
    /// Drops what the simulation at `now` no longer needs: seeds and places at once older
    /// than [`PENDING_LIMIT`], crossfades over `MAX_SIM_ADVANCE` before it.
    pub(super) fn step(&mut self, now: MonoTime) {
        let pending = |since: MonoTime| {
            since
                .checked_add(PENDING_LIMIT)
                .is_none_or(|limit| now < limit)
        };
        self.seeds.retain(|_, seed| pending(seed.seeded_at));
        self.at_once.retain(|_, &mut since| pending(since));
        self.running.retain(|_, running| {
            running
                .end
                .and_then(|end| end.checked_add(MAX_SIM_ADVANCE))
                .is_none_or(|kept| now < kept)
        });
    }

    /// The images of the declared effects' crossfades go once their windows' transitions
    /// (`moving`) no longer hold the effects.
    pub(super) fn keep_declared(&mut self, moving: impl Fn(WindowId) -> bool) {
        self.running
            .retain(|&id, running| running.progress.is_some() || moving(id));
    }

    /// The mix window `id` shows when its declared state effect gives `mix`: from where the
    /// crossfade it went on from was, to 1 (as grid's crossfade's goes on: J-6207).
    pub(super) fn declared_mix(&self, id: WindowId, mix: f64) -> f64 {
        match self.running.get(&id) {
            Some(running) if running.declared.is_some() => running.mix(mix),
            _ => mix,
        }
    }

    /// How many windows cross-fade by a declared state effect, seeded or running (tests
    /// only).
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(super) fn declared_len(&self) -> usize {
        let seeded = self
            .seeds
            .iter()
            .filter(|(_, seed)| matches!(seed.motion, SeedMotion::Declared(_)))
            .map(|(id, _)| id);
        let running = self
            .running
            .iter()
            .filter(|(_, running)| running.declared.is_some())
            .map(|(id, _)| id);
        seeded
            .chain(running)
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    }

    /// How many windows cross-fade, seeded or running.
    pub(super) fn len(&self) -> usize {
        self.seeds
            .keys()
            .chain(self.running.keys())
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    }

    /// Every crossfade ends now.
    pub(super) fn clear(&mut self) {
        self.seeds.clear();
        self.at_once.clear();
        self.running.clear();
    }

    /// Window `id`'s crossfades end.
    pub(super) fn forget(&mut self, id: WindowId) {
        self.seeds.remove(&id);
        self.at_once.remove(&id);
        self.running.remove(&id);
    }

    /// The windows whose declared state effects keep an image that `lost` holds for gone (none:
    /// every image goes), with when their effects took effect.
    pub(super) fn declared_losing(
        &self,
        lost: Option<&dyn Fn(&G) -> bool>,
    ) -> Vec<(WindowId, MonoTime)> {
        self.running
            .iter()
            .filter(|(_, r)| match lost {
                Some(lost) => r.image.as_ref().is_some_and(lost),
                None => true,
            })
            .filter_map(|(&id, r)| Some((id, r.declared?)))
            .collect()
    }

    /// The crossfades whose images `lost` holds for end.
    pub(super) fn lose(&mut self, lost: &impl Fn(&G) -> bool) {
        let lost = |image: &Option<G>| image.as_ref().is_some_and(lost);
        self.seeds.retain(|_, seed| !lost(&seed.image));
        self.running.retain(|_, running| !lost(&running.image));
    }

    /// Whether a crossfade of window `id` is seeded or runs (`Fx::rests`).
    pub(super) fn holds(&self, id: WindowId) -> bool {
        self.seeds.contains_key(&id) || self.running.contains_key(&id)
    }

    /// Window `id`'s frame at rest at `rest`, as its crossfade draws it at `target`: where it
    /// is drawn and how far its new contents show; `None` without a crossfade there.
    pub(super) fn sample(
        &self,
        id: WindowId,
        rest: Rect<f64, GlobalLogical>,
        target: MonoTime,
    ) -> Option<(Rect<f64, GlobalLogical>, f64)> {
        let running = self.running.get(&id)?;
        let progress = running.at(target)?;
        Some((between(running.from, rest, progress), running.mix(progress)))
    }
}

impl<G> Fx<G> {
    /// The policy's command put window `id`, whose frame rested at `from`, elsewhere with the
    /// crossfade `spec` at `now`: the crossfade waits for the window's transaction
    /// ([`Fx::start_crossfade`]). `None` if one waits already (its old contents are the same).
    pub(crate) fn seed_crossfade(
        &mut self,
        id: WindowId,
        from: Rect<f64, GlobalLogical>,
        spec: &TransitionSpec,
        now: MonoTime,
    ) -> Option<CrossfadeId> {
        let now = self.change(now);
        if self.crossfades.seeds.contains_key(&id) {
            return None;
        }
        self.crossfades.at_once.remove(&id);
        let crossfade = CrossfadeId(self.crossfades.next);
        self.crossfades.next += 1;
        self.crossfades.seeds.insert(
            id,
            Seed {
                id: crossfade,
                image: None,
                from,
                motion: SeedMotion::Built(spec.clone()),
                seeded_at: now,
            },
        );
        Some(crossfade)
    }

    /// The change of window `id`'s size state at `now` (its frame resting at `from`) runs
    /// the declared state effect `choice` names: like [`Fx::seed_crossfade`], it waits for
    /// the window's transaction, with the old contents' image.
    pub(crate) fn seed_declared_crossfade(
        &mut self,
        id: WindowId,
        from: Rect<f64, GlobalLogical>,
        choice: &DeclaredChoice,
        now: MonoTime,
    ) -> Option<CrossfadeId> {
        let now = self.change(now);
        if self.crossfades.seeds.contains_key(&id) {
            return None;
        }
        self.crossfades.at_once.remove(&id);
        let crossfade = CrossfadeId(self.crossfades.next);
        self.crossfades.next += 1;
        self.crossfades.seeds.insert(
            id,
            Seed {
                id: crossfade,
                image: None,
                from,
                motion: SeedMotion::Declared(choice.clone()),
                seeded_at: now,
            },
        );
        Some(crossfade)
    }

    /// The image of crossfade `crossfade`'s old contents, or `None` if none could be made,
    /// which ends it (a declared state effect's with it, at once, as its image's end does).
    /// Nothing for a crossfade that ended, or for one whose window's crossfade went on from
    /// another (its image is not needed).
    pub(crate) fn give_crossfade_image(&mut self, crossfade: CrossfadeId, image: Option<G>) {
        let Crossfades { seeds, running, .. } = &mut self.crossfades;
        if let Some((&id, seed)) = seeds.iter_mut().find(|(_, s)| s.id == crossfade) {
            match image {
                Some(image) => seed.image = Some(image),
                None => {
                    seeds.remove(&id);
                }
            }
        } else if let Some((&id, run)) = running.iter_mut().find(|(_, r)| r.id == crossfade) {
            match image {
                Some(image) => run.image = Some(image),
                None => {
                    let ended = running
                        .remove(&id)
                        .and_then(|run| Some((id, run.declared?)));
                    self.end_declared_states(ended.into_iter().collect());
                }
            }
        }
    }

    /// Window `id`'s transaction let its new place, `to`, go at `now`: its seeded crossfade
    /// starts, from where its frame is drawn now (its old place, or where a crossfade on its
    /// way has it, going on with that one's image and mix: see the module documentation);
    /// after [`Fx::place_at_once`], the crossfade on its way ends. Nothing otherwise (a
    /// later place of the same release).
    pub(crate) fn start_crossfade(
        &mut self,
        id: WindowId,
        to: Rect<f64, GlobalLogical>,
        now: MonoTime,
    ) {
        let now = self.change(now);
        if self.crossfades.at_once.remove(&id).is_some() {
            let declared = self.crossfades.running.remove(&id).and_then(|r| r.declared);
            self.end_declared_state(id, declared, now);
            return;
        }
        let Some(seed) = self.crossfades.seeds.remove(&id) else {
            return;
        };
        let before = self.crossfades.running.remove(&id);
        let declared_before = before.as_ref().and_then(|running| running.declared);
        // Where the frame is drawn and how much of the new contents shows, for a crossfade
        // (built-in, or a declared state effect's) on its way.
        let on_its_way = before.and_then(|running| {
            let (drawn, mix) = match running.progress {
                Some(_) => {
                    let progress = running.at(now)?;
                    (
                        between(running.from, running.to, progress),
                        running.mix(progress),
                    )
                }
                None => {
                    let (visual, _) = self.look_with(id, running.to, now, false);
                    (visual.drawn, running.mix(visual.crossfade?))
                }
            };
            Some((drawn, mix, running))
        });
        let Seed {
            id: cid,
            image,
            motion,
            from,
            ..
        } = seed;
        let from = on_its_way.as_ref().map_or(from, |(drawn, ..)| *drawn);
        // The crossfade on its way, with its image, goes on: the image under its own name (the
        // seed's image is not needed, and goes if it comes later), at its mix; without one, the
        // seed's image from none of the new contents. A declared state effect goes on the same
        // way (M8 R C4-1).
        let (id_of, image, mix_from) = match on_its_way {
            Some((_, mix, running)) if running.image.is_some() => (running.id, running.image, mix),
            _ => (cid, image, 0.0),
        };
        let spec = match motion {
            SeedMotion::Built(spec) => spec,
            SeedMotion::Declared(choice) => {
                match self.start_declared_state(id, choice, from, to, now) {
                    Ok(()) => {
                        // The effect gives the mix from here.
                        self.crossfades.running.insert(
                            id,
                            Running {
                                id: id_of,
                                image,
                                from,
                                to,
                                progress: None,
                                declared: Some(now),
                                mix_from,
                                end: None,
                            },
                        );
                        return;
                    }
                    Err(Some(spec)) => spec,
                    Err(None) => {
                        self.end_declared_state(id, declared_before, now);
                        return;
                    }
                }
            }
        };
        self.end_declared_state(id, declared_before, now);
        let progress = Anim::new(0.0, 1.0, now, spec.duration, spec.curve);
        self.crossfades.running.insert(
            id,
            Running {
                id: id_of,
                image,
                from,
                to,
                progress: Some(progress),
                declared: None,
                mix_from,
                end: now.checked_add(spec.duration),
            },
        );
    }

    /// Starts the declared state effect `choice` names on window `id` at `now`, from `old`
    /// (where its frame is drawn) to its new rest `to`, as the window's transition; else the
    /// built-in crossfade the choice says without it (`Err(Some)`), or none (`Err(None)`).
    fn start_declared_state(
        &mut self,
        id: WindowId,
        mut choice: DeclaredChoice,
        old: Rect<f64, GlobalLogical>,
        to: Rect<f64, GlobalLogical>,
        now: MonoTime,
    ) -> Result<(), Option<TransitionSpec>> {
        if let Some(context) = choice.context.as_deref_mut() {
            context.rest = to;
            context.old = Some(old);
        }
        match self.start_declared(id, &choice, now) {
            Ok(run) => {
                self.push_run(id, now, true, run);
                Ok(())
            }
            Err(Instead::Otherwise) => match choice.otherwise.built_in() {
                TransitionChoice::Animate(spec) if spec.effect == EffectKind::Crossfade => {
                    Err(Some(spec.clone()))
                }
                _ => Err(None),
            },
            Err(Instead::AtOnce) => Err(None),
        }
    }

    /// The command (or a snap) at `now` puts window `id` elsewhere at once: the seed that
    /// waits for its transaction goes, and its crossfade on its way ends when the transaction
    /// lets the new place go ([`Fx::start_crossfade`]).
    pub(crate) fn place_at_once(&mut self, id: WindowId, now: MonoTime) {
        let now = self.change(now);
        self.crossfades.seeds.remove(&id);
        if self.crossfades.running.contains_key(&id) {
            self.crossfades.at_once.insert(id, now);
        }
    }

    /// The user takes window `id` in hand at `now` (a move or resize: the window follows the
    /// pointer where it rests): its crossfade ends now, the seed that waits with it (CP-M4-4
    /// R2's review: a drag and its unsnap seed nothing that would end it).
    pub(crate) fn end_crossfade(&mut self, id: WindowId, now: MonoTime) {
        let now = self.change(now);
        let declared = self.crossfades.running.get(&id).and_then(|r| r.declared);
        self.crossfades.forget(id);
        self.end_declared_state(id, declared, now);
    }

    /// The declared state effects of `ended` (windows, and when they took effect) end now as
    /// their crossfades' images went (the session locked, the device lost, a copy dropped):
    /// the windows are at their rests at once, as grid's crossfade ends then (E4's parity; it
    /// replaces J-6253's known point that they went on with the new contents).
    pub(super) fn end_declared_states(&mut self, ended: Vec<(WindowId, MonoTime)>) {
        let Some(now) = self.sim.now() else {
            return;
        };
        for (id, at) in ended {
            self.end_declared_state(id, Some(at), now);
        }
    }

    /// The declared state effect that took effect `declared` on window `id` (beside its
    /// transition, or as it) ends at `now` as its crossfade does: the window is at its rest
    /// at once, if that effect is still the latest change there.
    fn end_declared_state(&mut self, id: WindowId, declared: Option<MonoTime>, now: MonoTime) {
        let Some(at) = declared else {
            return;
        };
        let runs_it = |timeline: Option<&super::Transition>| {
            timeline.and_then(|t| t.steps.back()).is_some_and(|step| {
                step.effective_at == at && matches!(step.motion, Motion::Declared(_))
            })
        };
        if runs_it(self.placed.get(&(id, Place::Crossfade))) {
            self.push_placed(id, Place::Crossfade, now, true, Motion::AtOnce);
        } else if runs_it(self.transitions.get(&id)) {
            self.push_step(id, now, true, Motion::AtOnce);
        }
    }

    /// Whether a crossfade of window `id` is seeded or runs: it shows the window's old
    /// contents.
    pub(crate) fn crossfades(&self, id: WindowId) -> bool {
        self.crossfades.holds(id)
    }

    /// The image of window `id`'s old contents while its crossfade runs.
    pub(crate) fn crossfade_image(&self, id: WindowId) -> Option<&G> {
        self.crossfades.running.get(&id)?.image.as_ref()
    }
}

/// The rectangle `t` of the way from `from` to `to`, edge by edge.
pub(super) fn between(
    from: Rect<f64, GlobalLogical>,
    to: Rect<f64, GlobalLogical>,
    t: f64,
) -> Rect<f64, GlobalLogical> {
    let lerp = |a: f64, b: f64| a + (b - a) * t;
    let (w, h) = (
        lerp(from.width(), to.width()),
        lerp(from.height(), to.height()),
    );
    Size::new(w, h)
        .and_then(|size| {
            Rect::new(
                Point::new(lerp(from.left(), to.left()), lerp(from.top(), to.top())),
                size,
            )
        })
        .unwrap_or(to)
}
