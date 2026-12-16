// SPDX-License-Identifier: GPL-3.0-or-later
//! An output scene without pixels that counts its invalidations and records its encode
//! plans.

use koke_geom::{Framebuffer, Size};

use crate::output::{EncodePlan, OutputSceneOps};

/// More plans than any test sets: a loop that no longer ends then fails instead of filling
/// the memory.
const MAX_ENCODES: usize = 10_000;

/// An output scene for render-state tests: a size, an invalidation counter and the encode
/// plans it was given.
#[derive(Debug)]
pub struct FakeOutputScene {
    size: Size<i32, Framebuffer>,
    invalidations: usize,
    encodes: Vec<EncodePlan>,
}

impl FakeOutputScene {
    /// A scene of `size` that was never invalidated nor given an encode plan.
    pub fn new(size: Size<i32, Framebuffer>) -> Self {
        Self {
            size,
            invalidations: 0,
            encodes: Vec::new(),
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
}
