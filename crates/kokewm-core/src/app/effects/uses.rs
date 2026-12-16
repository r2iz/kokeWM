// SPDX-License-Identifier: GPL-3.0-or-later
//! Which heavy effects each submission used (ADR-027 decisions 12 and 13): the scenes say what
//! they drew with an effect (a ghost, a crossfade, a mesh, an overview, the cube), and which
//! kinds of pass ran for an effect with them (the layers they sample, an overview's mips, the
//! output's post-processing); the copies of snapshots queued for an effect run in the next
//! submission's snapshot pass.
//! An output's submission takes what its scene used, and the snapshots queued since the last
//! submission; the trial markers learn the effects used, and the GPU time budget, once the
//! submission settles, which effects each kind of its passes drew for.
//!
//! The users' shaders a scene drew (G5, by their keys) go the same way: their trials learn of
//! the submission, the user watch of what the output's frame drew once it settles. A scene
//! asks for a shader's draw with its pipeline; only those the submission drew count (the
//! frame's common budget may refuse one, which then draws its fallback: koke-render's verdict,
//! which the backends hand over; J-7397). A pipeline a submission drew that its own scene did
//! not ask for (a UI fill another output's frame queued and its budget refused, which the
//! renderer's next submission draws: CX15-4) counts for the shaders whose scenes asked for it
//! last, so that its trial and its time are the drawing submission's.
//!
//! A snapshot copy is the submission's that records it: the next output's frame, or a
//! capture's or a flush of the uploads that comes first (CP-M4-4 R2-6, which corrected
//! J-1114). A capture's without a frame is timed with its output's frames; a flush's, and an
//! offscreen capture's, times are not read: their trials learn of the use, the budget does
//! not see their time.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use koke_render::UserDrawKey;
use koke_resource::retire::GpuPoint;

use super::budget::user::ShaderKey;
use super::{Effect, PassEffects, PassKind};
use crate::input::OutputId;

/// The submissions remembered until they settle: more than the frames in flight of every
/// output.
const REMEMBERED: usize = 64;

/// What the effects used, by scene and by submission.
#[derive(Debug, Default)]
pub(crate) struct EffectUses {
    /// The effects whose snapshot copies are queued and in no submission yet.
    snapshots: BTreeSet<Effect>,
    /// What each output's latest scene used.
    scenes: BTreeMap<OutputId, Scene>,
    /// What each submission drew, the latest last.
    submitted: VecDeque<(OutputId, GpuPoint, SubmissionUses)>,
    /// The users' shaders any scene asked to draw, by their pipelines (one key per declared
    /// shader that drew: a few).
    asked: HashMap<UserDrawKey, BTreeSet<ShaderKey>>,
    /// How many submissions drew each user's shader (the GPU tests only).
    #[cfg(all(test, feature = "gpu-tests"))]
    drawn: BTreeMap<ShaderKey, u64>,
}

/// What a scene used.
#[derive(Debug, Default)]
struct Scene {
    /// Drawn with it (in its scene pass, or by its passes).
    drawn: BTreeSet<Effect>,
    /// What its passes ran for.
    passes: PassEffects<Effect>,
    /// The users' shaders it asked to draw, with their pipelines.
    shaders: BTreeMap<ShaderKey, UserDrawKey>,
}

/// What an output's submission used ([`EffectUses::submitted`]): for the trial markers.
#[derive(Debug, Default)]
pub(crate) struct Used {
    pub(crate) effects: BTreeSet<Effect>,
    pub(crate) shaders: BTreeSet<ShaderKey>,
}

/// What a submission drew, for the watches once it settles ([`EffectUses::take`]): the effects
/// each kind of its passes drew for, and the users' shaders it drew.
#[derive(Debug, Default)]
pub(crate) struct SubmissionUses {
    pub(crate) passes: PassEffects<Effect>,
    pub(crate) shaders: BTreeSet<ShaderKey>,
}

impl EffectUses {
    /// The copy of a snapshot for `effect` is queued.
    pub(crate) fn snapshot_queued(&mut self, effect: Effect) {
        self.snapshots.insert(effect);
    }

    /// `output` begins a scene: it has used nothing yet.
    pub(crate) fn begin_scene(&mut self, output: OutputId) {
        self.scenes.remove(&output);
    }

    /// `output`'s scene draws with `effect`.
    pub(crate) fn drawn(&mut self, output: OutputId, effect: Effect) {
        self.scenes.entry(output).or_default().drawn.insert(effect);
    }

    /// `output`'s scene asks to draw with the user's shader `key`, by `pipeline`.
    pub(crate) fn shader_drawn(&mut self, output: OutputId, key: ShaderKey, pipeline: UserDrawKey) {
        self.asked.entry(pipeline).or_default().insert(key);
        self.scenes
            .entry(output)
            .or_default()
            .shaders
            .insert(key, pipeline);
    }

    /// `output`'s scene ran a pass of `kind` for `effect` (it samples a layer, its overview's
    /// mips, it post-processes).
    pub(crate) fn pass(&mut self, output: OutputId, kind: PassKind, effect: Effect) {
        let scene = self.scenes.entry(output).or_default();
        scene.drawn.insert(effect);
        scene.passes = std::mem::take(&mut scene.passes).with(kind, effect);
    }

    /// How many submissions drew the user's shader `key` (tests only: the losses' GPU tests see
    /// a shader drawn again in a new generation).
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn times_drawn(&self, key: &ShaderKey) -> u64 {
        self.drawn.get(key).copied().unwrap_or(0)
    }

    /// How many effects have snapshot copies queued that no submission took yet (tests only:
    /// a window shot's submission takes them).
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn snapshots_queued(&self) -> usize {
        self.snapshots.len()
    }

    /// `output`'s latest scene was submitted as `point`, drawing the users' pipelines `drawn`:
    /// the effects it used, with the snapshots queued since the last submission, and the users'
    /// shaders it asked for whose pipelines it drew.
    pub(crate) fn submitted(
        &mut self,
        output: OutputId,
        point: GpuPoint,
        drawn: &[UserDrawKey],
    ) -> Used {
        let scene = self.scenes.remove(&output).unwrap_or_default();
        let snapshots = std::mem::take(&mut self.snapshots);
        let mut passes = scene.passes;
        for &effect in &snapshots {
            passes = passes.with(PassKind::Snapshot, effect);
        }
        let mut shaders = BTreeSet::new();
        for pipeline in drawn {
            let own: BTreeSet<ShaderKey> = scene
                .shaders
                .iter()
                .filter(|(_, asked)| *asked == pipeline)
                .map(|(key, _)| *key)
                .collect();
            if own.is_empty() {
                shaders.extend(self.asked.get(pipeline).into_iter().flatten().copied());
            } else {
                shaders.extend(own);
            }
        }
        #[cfg(all(test, feature = "gpu-tests"))]
        for key in &shaders {
            *self.drawn.entry(*key).or_default() += 1;
        }
        self.remember(
            output,
            point,
            SubmissionUses {
                passes,
                shaders: shaders.clone(),
            },
        );
        let mut effects = scene.drawn;
        effects.extend(snapshots);
        Used { effects, shaders }
    }

    /// A submission other than an output's frame (a capture's, a flush of the uploads),
    /// `point`, recorded the snapshot copies queued before it: they are its own, and the next
    /// frame's submission does not take them (CP-M4-4 R2-6). Remembered for `timed_by`, the
    /// output whose frames' times read the submission's (a capture's without a frame), if
    /// any. The effects they were for.
    pub(crate) fn snapshots_recorded(
        &mut self,
        point: GpuPoint,
        timed_by: Option<OutputId>,
    ) -> BTreeSet<Effect> {
        let snapshots = std::mem::take(&mut self.snapshots);
        if let Some(output) = timed_by
            && !snapshots.is_empty()
        {
            let passes = snapshots
                .iter()
                .fold(PassEffects::default(), |passes, &effect| {
                    passes.with(PassKind::Snapshot, effect)
                });
            let shaders = BTreeSet::new();
            self.remember(output, point, SubmissionUses { passes, shaders });
        }
        snapshots
    }

    /// Remembers what `output`'s submission `point` drew, until it settles.
    fn remember(&mut self, output: OutputId, point: GpuPoint, uses: SubmissionUses) {
        if self.submitted.len() == REMEMBERED {
            self.submitted.pop_front();
        }
        self.submitted.push_back((output, point, uses));
    }

    /// What `output`'s submission `point` drew (nothing if it is not remembered); forgotten
    /// from now on.
    pub(crate) fn take(&mut self, output: OutputId, point: GpuPoint) -> SubmissionUses {
        match self
            .submitted
            .iter()
            .position(|(o, p, _)| *o == output && *p == point)
        {
            Some(at) => self
                .submitted
                .remove(at)
                .map(|(_, _, uses)| uses)
                .unwrap_or_default(),
            None => SubmissionUses::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use koke_resource::retire::GpuPoint;

    use super::EffectUses;
    use crate::app::effects::{Effect, PassEffects, PassKind};
    use crate::input::OutputId;

    fn point(n: u64) -> GpuPoint {
        GpuPoint::new(n)
    }

    /// A submission takes what its output's scene used and the snapshots queued before it;
    /// the next one of the output takes only what its own scene used.
    #[test]
    fn a_submission_takes_its_scenes_uses_and_the_queued_snapshots() {
        let (a, b) = (OutputId(1), OutputId(2));
        let mut uses = EffectUses::default();
        uses.snapshot_queued(Effect::Crossfade);
        uses.begin_scene(a);
        uses.drawn(a, Effect::Zap);
        uses.pass(a, PassKind::Layer, Effect::Crossfade);
        uses.begin_scene(b);

        let used = uses.submitted(a, point(5), &[]).effects;
        assert_eq!(
            used.into_iter().collect::<Vec<_>>(),
            [Effect::Zap, Effect::Crossfade]
        );
        assert!(uses.submitted(b, point(6), &[]).effects.is_empty());
        assert_eq!(
            uses.take(a, point(5)).passes,
            PassEffects::default()
                .with(PassKind::Snapshot, Effect::Crossfade)
                .with(PassKind::Layer, Effect::Crossfade)
        );
        assert_eq!(
            uses.take(a, point(5)).passes,
            PassEffects::default(),
            "forgotten"
        );
        assert_eq!(uses.take(b, point(6)).passes, PassEffects::default());
    }

    /// CP-M4-4 R2-6: a submission other than an output's frame (a capture's, a flush of the
    /// uploads) records the snapshot copies queued before it: they are its own, not the next
    /// frame's; a capture's of an output whose times that output reads is remembered, so that
    /// its Snapshot pass goes to the budget with its effects.
    #[test]
    fn the_snapshots_go_with_the_submission_that_records_them() {
        let a = OutputId(1);
        let mut uses = EffectUses::default();
        uses.snapshot_queued(Effect::Crossfade);
        uses.begin_scene(a);
        uses.drawn(a, Effect::Zap);

        let recorded = uses.snapshots_recorded(point(4), Some(a));
        assert_eq!(
            recorded.into_iter().collect::<Vec<_>>(),
            [Effect::Crossfade]
        );
        assert_eq!(
            uses.submitted(a, point(5), &[])
                .effects
                .into_iter()
                .collect::<Vec<_>>(),
            [Effect::Zap],
            "the frame after it has its scene's alone"
        );
        assert_eq!(
            uses.take(a, point(4)).passes,
            PassEffects::default().with(PassKind::Snapshot, Effect::Crossfade)
        );
        assert_eq!(uses.take(a, point(5)).passes, PassEffects::default());

        uses.snapshot_queued(Effect::Zap);
        let flushed = uses.snapshots_recorded(point(6), None);
        assert_eq!(flushed.into_iter().collect::<Vec<_>>(), [Effect::Zap]);
        assert_eq!(
            uses.take(a, point(6)).passes,
            PassEffects::default(),
            "no output's"
        );
        assert!(uses.snapshots_recorded(point(7), Some(a)).is_empty());
        assert_eq!(
            uses.take(a, point(7)).passes,
            PassEffects::default(),
            "nothing to keep"
        );
    }

    /// G5: the users' shaders a scene drew are its submission's: the trials learn of their use
    /// at the submission, the user watch of what each output's frame drew once it settles.
    #[test]
    fn the_users_shaders_a_scene_drew_are_its_submissions() {
        let (a, b) = (OutputId(1), OutputId(2));
        let (x, y) = ([1; 32], [2; 32]);
        let mut uses = EffectUses::default();
        uses.begin_scene(a);
        uses.shader_drawn(a, x, pipeline(1));
        uses.shader_drawn(a, y, pipeline(2));
        uses.begin_scene(b);
        uses.shader_drawn(b, y, pipeline(2));
        uses.begin_scene(b);
        let used = uses.submitted(a, point(1), &[pipeline(2), pipeline(1)]);
        assert_eq!(used.shaders.into_iter().collect::<Vec<_>>(), [x, y]);
        assert!(used.effects.is_empty());
        assert!(
            uses.submitted(b, point(2), &[]).shaders.is_empty(),
            "a new scene drew none"
        );
        let settled = uses.take(a, point(1));
        assert_eq!(settled.shaders.into_iter().collect::<Vec<_>>(), [x, y]);
        assert_eq!(settled.passes, PassEffects::default());
        assert!(uses.take(a, point(1)).shaders.is_empty(), "forgotten");
    }

    /// J-7397: a shader the scene asked for whose pipeline its submission did not draw (the
    /// frame's common budget refused it: it drew its fallback) is not used, by the trials or
    /// the watch.
    #[test]
    fn a_shader_the_submission_did_not_draw_is_not_used() {
        let a = OutputId(1);
        let (x, y) = ([1; 32], [2; 32]);
        let mut uses = EffectUses::default();
        uses.begin_scene(a);
        uses.shader_drawn(a, x, pipeline(1));
        uses.shader_drawn(a, y, pipeline(2));
        let used = uses.submitted(a, point(1), &[pipeline(2)]);
        assert_eq!(used.shaders.into_iter().collect::<Vec<_>>(), [y]);
        assert_eq!(
            uses.take(a, point(1))
                .shaders
                .into_iter()
                .collect::<Vec<_>>(),
            [y]
        );
    }

    /// CX15-4: a UI fill A's frame queued and A's budget refused, which B's submission drew:
    /// B's submission used its shader, and B's settled frame holds it beside B's own, so that
    /// the watch weighs it with B's times (an overrun sends both back).
    #[test]
    fn a_fill_queued_by_one_output_and_drawn_by_another_is_the_drawer_s() {
        let (a, b) = (OutputId(1), OutputId(2));
        let (x, y) = ([1; 32], [2; 32]);
        let mut uses = EffectUses::default();
        uses.begin_scene(a);
        uses.shader_drawn(a, x, pipeline(1));
        assert!(
            uses.submitted(a, point(1), &[]).shaders.is_empty(),
            "A's budget refused it"
        );
        uses.begin_scene(b);
        uses.shader_drawn(b, y, pipeline(2));
        let used = uses.submitted(b, point(2), &[pipeline(2), pipeline(1)]);
        assert_eq!(used.shaders.into_iter().collect::<Vec<_>>(), [x, y]);
        assert_eq!(
            uses.take(b, point(2))
                .shaders
                .into_iter()
                .collect::<Vec<_>>(),
            [x, y]
        );
        assert!(uses.take(a, point(1)).shaders.is_empty());
    }

    fn pipeline(n: u8) -> koke_render::UserDrawKey {
        koke_render::UserDrawKey {
            shader: [n; 32],
            vertex: koke_render::UserVertex::Plane,
        }
    }

    /// The passes a scene ran for an effect (an overview's layers and mips, an output's
    /// post-processing) are its submission's, and their effects are used by it (J-1210).
    #[test]
    fn a_scenes_passes_are_its_submissions() {
        let a = OutputId(1);
        let mut uses = EffectUses::default();
        uses.begin_scene(a);
        uses.pass(a, PassKind::Layer, Effect::Expo);
        uses.pass(a, PassKind::MipGen, Effect::Expo);
        uses.pass(a, PassKind::Post, Effect::Fisheye);
        let used = uses.submitted(a, point(1), &[]).effects;
        assert_eq!(
            used.into_iter().collect::<Vec<_>>(),
            [Effect::Expo, Effect::Fisheye]
        );
        assert_eq!(
            uses.take(a, point(1)).passes,
            PassEffects::default()
                .with(PassKind::Layer, Effect::Expo)
                .with(PassKind::MipGen, Effect::Expo)
                .with(PassKind::Post, Effect::Fisheye)
        );
    }
}
