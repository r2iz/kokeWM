// SPDX-License-Identifier: GPL-3.0-or-later
use koke_geom::{OutputPhysical, Rect};

/// The region of a buffer that must be redrawn before it shows the current frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Repair {
    /// The whole buffer, given by the output rectangle.
    Full(Rect<i32, OutputPhysical>),
    /// The union of these rectangles, all inside the output rectangle.
    /// Empty means nothing changed.
    ///
    /// The rectangles may overlap. Repairs computed by this module never repeat a
    /// rectangle exactly, but they are not merged, so drawing each rectangle is only
    /// correct for idempotent operations such as clears and copies. Merge them
    /// before blending into the buffer.
    Partial(Vec<Rect<i32, OutputPhysical>>),
}

impl Repair {
    /// The rectangles to redraw; a full repair is its single output rectangle.
    ///
    /// The rectangles may overlap; see [`Repair::Partial`].
    pub fn rects(&self) -> &[Rect<i32, OutputPhysical>] {
        match self {
            Repair::Full(full) => std::slice::from_ref(full),
            Repair::Partial(rects) => rects,
        }
    }

    /// A partial repair of `damage` clipped to `full`, dropping rectangles outside
    /// it and exact duplicates.
    pub(crate) fn clipped(
        damage: impl IntoIterator<Item = Rect<i32, OutputPhysical>>,
        full: Rect<i32, OutputPhysical>,
    ) -> Self {
        let mut rects: Vec<Rect<i32, OutputPhysical>> = Vec::new();
        for rect in damage
            .into_iter()
            .filter_map(|rect| rect.intersection(&full))
        {
            if !rects.contains(&rect) {
                rects.push(rect);
            }
        }
        Repair::Partial(rects)
    }
}

/// The region of a scanout buffer to re-encode from the scene buffer.
///
/// `scene` is this frame's repair of the scene buffer and `scanout_age_repair`
/// the repair the scanout buffer needs because of its own age. The encode must
/// cover both; if either is full, the encode is full.
pub fn scanout_encode_damage(
    scene: &Repair,
    scanout_age_repair: &Repair,
    full: Rect<i32, OutputPhysical>,
) -> Repair {
    match (scene, scanout_age_repair) {
        (Repair::Partial(scene), Repair::Partial(age)) => {
            Repair::clipped(scene.iter().chain(age).copied(), full)
        }
        _ => Repair::Full(full),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect<i32, OutputPhysical> {
        Rect::from_edges(l, t, r, b).unwrap()
    }

    fn full() -> Rect<i32, OutputPhysical> {
        rect(0, 0, 100, 50)
    }

    #[test]
    fn full_repair_rects_is_the_output_rect() {
        assert_eq!(Repair::Full(full()).rects(), &[full()]);
    }

    #[test]
    fn partial_repair_rects_are_its_rects() {
        let damage = vec![rect(1, 1, 2, 2), rect(5, 5, 9, 9)];
        assert_eq!(Repair::Partial(damage.clone()).rects(), damage.as_slice());
    }

    #[test]
    fn clipped_drops_outside_and_trims_overlapping_rects() {
        let repair = Repair::clipped(
            [
                rect(-10, -10, 5, 5),
                rect(200, 0, 210, 10),
                rect(90, 40, 120, 60),
            ],
            full(),
        );
        assert_eq!(
            repair,
            Repair::Partial(vec![rect(0, 0, 5, 5), rect(90, 40, 100, 50)])
        );
    }

    #[test]
    fn clipped_drops_exact_duplicates() {
        let repair = Repair::clipped(
            [
                rect(0, 0, 10, 10),
                rect(90, 40, 120, 60),
                rect(0, 0, 10, 10),
                rect(90, 40, 110, 70),
            ],
            full(),
        );
        assert_eq!(
            repair,
            Repair::Partial(vec![rect(0, 0, 10, 10), rect(90, 40, 100, 50)])
        );
    }

    #[test]
    fn encode_does_not_repeat_rects_shared_by_scene_and_scanout_age_repair() {
        let scene = Repair::Partial(vec![rect(0, 0, 10, 10)]);
        let age = Repair::Partial(vec![rect(0, 0, 10, 10), rect(20, 20, 30, 30)]);
        let encode = scanout_encode_damage(&scene, &age, full());
        assert_eq!(
            encode,
            Repair::Partial(vec![rect(0, 0, 10, 10), rect(20, 20, 30, 30)])
        );
    }

    #[test]
    fn encode_is_union_of_scene_and_scanout_age_repair() {
        let scene = Repair::Partial(vec![rect(0, 0, 10, 10)]);
        let age = Repair::Partial(vec![rect(20, 20, 30, 30)]);
        let encode = scanout_encode_damage(&scene, &age, full());
        assert_eq!(
            encode,
            Repair::Partial(vec![rect(0, 0, 10, 10), rect(20, 20, 30, 30)])
        );
    }

    #[test]
    fn encode_is_full_when_scene_is_full() {
        let age = Repair::Partial(vec![rect(20, 20, 30, 30)]);
        let encode = scanout_encode_damage(&Repair::Full(full()), &age, full());
        assert_eq!(encode, Repair::Full(full()));
    }

    #[test]
    fn encode_is_full_when_scanout_age_repair_is_full() {
        let scene = Repair::Partial(vec![rect(0, 0, 10, 10)]);
        let encode = scanout_encode_damage(&scene, &Repair::Full(full()), full());
        assert_eq!(encode, Repair::Full(full()));
    }

    #[test]
    fn encode_of_two_empty_repairs_is_empty() {
        let none = Repair::Partial(Vec::new());
        assert_eq!(
            scanout_encode_damage(&none, &none, full()),
            Repair::Partial(Vec::new())
        );
    }

    #[test]
    fn encode_is_clipped_to_the_output() {
        let scene = Repair::Partial(vec![rect(95, 45, 105, 55)]);
        let none = Repair::Partial(Vec::new());
        assert_eq!(
            scanout_encode_damage(&scene, &none, full()),
            Repair::Partial(vec![rect(95, 45, 100, 50)])
        );
    }
}
