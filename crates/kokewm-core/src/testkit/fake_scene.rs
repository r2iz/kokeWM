// SPDX-License-Identifier: GPL-3.0-or-later
//! An output scene without pixels that counts its invalidations, records its encode plans and
//! what its frames were told of the single pass, and is stale or holds a cursor as a test says.

use koke_geom::{Framebuffer, Size};

use crate::output::{EncodePlan, OutputSceneOps};

/// More plans than any test sets: a loop that no longer ends then fails instead of filling
/// the memory.
const MAX_ENCODES: usize = 10_000;

/// An output scene for render-state tests: a size, an invalidation counter, the encode plans it
/// was given, and what each frame was told of the single pass. Whether it is stale and whether
/// it holds a cursor are the test's to say: neither a frame nor an invalidation changes them.
#[derive(Debug)]
pub struct FakeOutputScene {
    size: Size<i32, Framebuffer>,
    invalidations: usize,
    encodes: Vec<EncodePlan>,
    stale: bool,
    held_cursor: bool,
    single_pass_history: Vec<bool>,
}

impl FakeOutputScene {
    /// A scene of `size` that was never invalidated nor given an encode plan, not stale and
    /// without a cursor.
    pub fn new(size: Size<i32, Framebuffer>) -> Self {
        Self {
            size,
            invalidations: 0,
            encodes: Vec::new(),
            stale: false,
            held_cursor: false,
            single_pass_history: Vec::new(),
        }
    }

    /// How many times the scene was invalidated.
    pub fn invalidations(&self) -> usize {
        self.invalidations
    }

    /// The encode plans set so far, oldest first.
    #[cfg(test)]
    pub(crate) fn encodes(&self) -> &[EncodePlan] {
        &self.encodes
    }

    /// Makes the scene stale, as after a frame in a single pass, or whole again.
    #[cfg(test)]
    pub(crate) fn set_stale(&mut self, stale: bool) {
        self.stale = stale;
    }

    /// The scene's tile holds a cursor from now on, or none.
    #[cfg(test)]
    pub(crate) fn set_held_cursor(&mut self, held: bool) {
        self.held_cursor = held;
    }

    /// What was told of the single pass so far, oldest first. A frame made anew before it is
    /// presented is told again: the latest one holds.
    #[cfg(test)]
    pub(crate) fn single_pass_history(&self) -> &[bool] {
        &self.single_pass_history
    }
}

/// The fake scene's glasses: its table is the first generation's, and it keeps no blur (none
/// is stale).
impl crate::app::effects::SceneGlasses for FakeOutputScene {
    fn backdrop_table(&self) -> crate::elements::ui::aero::BackdropTable {
        crate::elements::ui::aero::BackdropTable::new(0)
    }

    fn glass_stats(&self) -> koke_render::GlassStats {
        koke_render::GlassStats::default()
    }

    fn stale_glasses(&self) -> Vec<(koke_render::ops::GlassId, u64)> {
        Vec::new()
    }

    fn retain_stale(&mut self, _: &dyn Fn(koke_render::ops::GlassId) -> bool) {}

    fn forget_glass(&mut self, _: koke_render::ops::GlassId) {}
}

impl OutputSceneOps for FakeOutputScene {
    fn invalidate(&mut self) {
        self.invalidations += 1;
    }

    fn size(&self) -> Size<i32, Framebuffer> {
        self.size
    }

    /// # Panics
    /// When [`MAX_ENCODES`] plans were set already: the test runs away.
    fn set_encode(&mut self, plan: &EncodePlan) {
        assert!(
            self.encodes.len() < MAX_ENCODES,
            "runaway: {MAX_ENCODES} encode plans set without the test ending"
        );
        self.encodes.push(*plan);
    }

    fn is_stale(&self) -> bool {
        self.stale
    }

    fn has_held_cursor(&self) -> bool {
        self.held_cursor
    }

    fn set_single_pass(&mut self, allow: bool) {
        self.single_pass_history.push(allow);
    }
}

#[cfg(test)]
mod tests {
    use koke_color::OutputColor;
    use koke_geom::Size;

    use super::FakeOutputScene;
    use crate::output::OutputSceneOps;

    #[test]
    fn records_the_encode_plans_in_order() {
        let mut scene = FakeOutputScene::new(Size::new(640, 480).expect("a valid size"));
        assert_eq!(scene.encodes(), []);

        let sdr = OutputColor::Sdr.encode_plan();
        scene.set_encode(&sdr);
        scene.set_encode(&sdr);

        assert_eq!(scene.encodes(), [sdr, sdr]);
        assert_eq!(scene.invalidations(), 0, "the caller invalidates");
    }

    #[test]
    fn counts_invalidations_and_keeps_its_size() {
        let size = Size::new(640, 480).expect("a valid size");
        let mut scene = FakeOutputScene::new(size);
        assert_eq!(scene.invalidations(), 0);

        scene.invalidate();
        scene.invalidate();

        assert_eq!(scene.invalidations(), 2);
        assert_eq!(scene.size(), size);
    }

    #[test]
    fn is_stale_and_holds_a_cursor_as_told_and_records_the_single_pass() {
        let mut scene = FakeOutputScene::new(Size::new(640, 480).expect("a valid size"));
        assert!(!scene.is_stale() && !scene.has_held_cursor());
        assert!(scene.single_pass_history().is_empty());

        scene.set_stale(true);
        scene.set_held_cursor(true);
        scene.set_single_pass(true);
        scene.set_single_pass(false);
        scene.invalidate();

        assert!(scene.is_stale(), "an invalidation draws nothing");
        assert!(scene.has_held_cursor());
        assert_eq!(scene.single_pass_history(), [true, false]);
        scene.set_stale(false);
        scene.set_held_cursor(false);
        assert!(!scene.is_stale() && !scene.has_held_cursor());
    }
}
