// SPDX-License-Identifier: GPL-3.0-or-later
//! The images a scene keeps from frame to frame for the masks users' shaders draw of its
//! glasses (`plan::shaded_mask`). Each frame draws its masks anew, but one that leased an image
//! for each would take the pool's room up between two of its maintenances.

use koke_geom::{Buffer, Size};
use koke_resource::pool::size_class;

/// The images of the latest frame's masks, in the order it asked for them.
#[derive(Debug)]
pub(crate) struct MaskImages<T> {
    kept: Vec<(Size<i32, Buffer>, T)>,
    /// How many of them the frame that goes on has taken.
    taken: usize,
}

impl<T> Default for MaskImages<T> {
    fn default() -> Self {
        Self {
            kept: Vec::new(),
            taken: 0,
        }
    }
}

impl<T: Clone> MaskImages<T> {
    /// The frame's next image, of at least `size` in each edge: the one kept, or in its place
    /// one that `lease` gives, of the size class that holds both. `None` if `lease` gives none
    /// (the kept one stays for the frames after).
    pub(crate) fn next<E>(
        &mut self,
        size: Size<i32, Buffer>,
        lease: impl FnOnce(Size<i32, Buffer>) -> Result<Option<T>, E>,
    ) -> Result<Option<T>, E> {
        let had = self.kept.get(self.taken);
        if let Some((_, image)) = had.filter(|(had, _)| had.w() >= size.w() && had.h() >= size.h())
        {
            self.taken += 1;
            return Ok(Some(image.clone()));
        }
        let size = match had {
            Some((had, _)) => class_of(had.w().max(size.w()), had.h().max(size.h())),
            None => class_of(size.w(), size.h()),
        }
        .unwrap_or(size);
        let Some(image) = lease(size)? else {
            return Ok(None);
        };
        let kept = (size, image.clone());
        match self.kept.get_mut(self.taken) {
            Some(place) => *place = kept,
            None => self.kept.push(kept),
        }
        self.taken += 1;
        Ok(Some(image))
    }

    /// Ends the frame: the images it did not take are let go.
    pub(crate) fn end_frame(&mut self) {
        self.kept.truncate(self.taken);
        self.taken = 0;
    }
}

/// The size of the pool's class of `width`x`height`, whose room an image takes anyway.
fn class_of(width: i32, height: i32) -> Option<Size<i32, Buffer>> {
    let edge = |px: i32| i32::try_from(size_class(u32::try_from(px).ok()?)?).ok();
    Size::new(edge(width)?, edge(height)?).ok()
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use super::*;

    fn size(w: i32, h: i32) -> Size<i32, Buffer> {
        Size::new(w, h).expect("a size")
    }

    /// Images named by the number of the lease that gave them; the sizes leased.
    #[derive(Default)]
    struct Leases(Vec<Size<i32, Buffer>>);

    impl Leases {
        fn next(&mut self, images: &mut MaskImages<usize>, of: Size<i32, Buffer>) -> usize {
            let image = images.next(of, |size| {
                self.0.push(size);
                Ok::<_, Infallible>(Some(self.0.len()))
            });
            image.expect("infallible").expect("an image")
        }
    }

    #[test]
    fn an_image_is_kept_while_the_frames_masks_fit_in_it() {
        let (mut images, mut leases) = (MaskImages::default(), Leases::default());
        for (w, h) in [(100, 60), (128, 64), (90, 40)] {
            assert_eq!(leases.next(&mut images, size(w, h)), 1);
            assert_eq!(leases.next(&mut images, size(10, 10)), 2, "the second mask");
            images.end_frame();
        }
        assert_eq!(leases.0, [size(128, 64), size(64, 64)], "of their class");
        assert_eq!(leases.next(&mut images, size(20, 100)), 3, "it grows");
        assert_eq!(leases.0[2], size(128, 128), "holding both");
    }

    #[test]
    fn an_image_a_frame_does_not_take_is_let_go() {
        let (mut images, mut leases) = (MaskImages::default(), Leases::default());
        leases.next(&mut images, size(64, 64));
        leases.next(&mut images, size(64, 64));
        images.end_frame();
        leases.next(&mut images, size(64, 64));
        images.end_frame();
        assert_eq!(images.kept.len(), 1);
        images.end_frame();
        assert!(images.kept.is_empty());
    }

    #[test]
    fn a_refused_image_leaves_the_kept_one() {
        let (mut images, mut leases) = (MaskImages::default(), Leases::default());
        leases.next(&mut images, size(64, 64));
        images.end_frame();
        let refused = images.next(size(200, 64), |_| Ok::<_, Infallible>(None));
        assert_eq!(refused, Ok(None));
        assert_eq!(leases.next(&mut images, size(64, 64)), 1);
        let lost = images.next(size(64, 64), |_| Err("lost"));
        assert_eq!(lost, Err("lost"));
    }
}
