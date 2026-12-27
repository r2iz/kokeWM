// SPDX-License-Identifier: GPL-3.0-or-later
//! The plain cursor over the cursor of the policy's that decorates it, as the one picture that
//! a cursor plane can show (ADR-028 decision 8): where the two lie in it ([`JoinedLayout`],
//! what the plane policy reads its size of), and its pixels, blended once for each pair of
//! pictures and kept while they stay ([`JoinedCursor`]).

use std::rc::Rc;

use koke_geom::{OutputFrame, OutputPhysical, Point, Size};

use crate::elements::scene::{SceneCursor, SceneImage, ScenePlanePicture, SceneSnapshot};

/// The bytes of a pixel (premultiplied ARGB8888).
const PIXEL: usize = 4;

/// Where the plain cursor's image and the policy's picture lie in the one that joins them.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct JoinedLayout {
    /// Its corner on the output.
    corner: Point<i32, OutputPhysical>,
    places: Places,
}

/// The size of the joined picture and the corners of its two parts in it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Places {
    size: Size<i32, OutputPhysical>,
    plain: (i32, i32),
    decoration: (i32, i32),
}

impl JoinedLayout {
    /// The layout of `scene`'s cursors on `out`. `None` if they are no two pictures in memory
    /// that show one pixel a physical pixel: no cursor of the policy's decorates the plain one,
    /// its picture is stretched, or the plain one is a client's surface.
    pub(crate) fn of(scene: &SceneSnapshot, out: &OutputFrame) -> Option<Self> {
        let (plain, decoration) = pictures(scene)?;
        if !scene.cursor_decoration.as_ref()?.shows_as_is(out.scale()) {
            return None;
        }
        let a = out.snap(plain.loc).ok()?;
        let b = out.snap(decoration.loc).ok()?;
        let corner = Point::new(a.x().min(b.x()), a.y().min(b.y()));
        let within = |at: Point<i32, OutputPhysical>| {
            Some((
                at.x().checked_sub(corner.x())?,
                at.y().checked_sub(corner.y())?,
            ))
        };
        let (plain_at, decoration_at) = (within(a)?, within(b)?);
        let far = |(x, y): (i32, i32), image: &SceneImage| {
            Some((
                x.checked_add(image.size.w())?,
                y.checked_add(image.size.h())?,
            ))
        };
        let (p, d) = (far(plain_at, plain)?, far(decoration_at, decoration)?);
        Some(Self {
            corner,
            places: Places {
                size: Size::new(p.0.max(d.0), p.1.max(d.1)).ok()?,
                plain: plain_at,
                decoration: decoration_at,
            },
        })
    }

    /// The size of the joined picture.
    pub(crate) fn size(&self) -> Size<i32, OutputPhysical> {
        self.places.size
    }
}

/// The plain cursor's image of `scene` and the policy's picture that decorates it.
fn pictures(scene: &SceneSnapshot) -> Option<(&SceneImage, &SceneImage)> {
    match (&scene.cursor, &scene.cursor_decoration) {
        (Some(SceneCursor::Image(plain)), Some(decoration)) if !decoration.replaces => {
            Some((plain, &decoration.picture))
        }
        _ => None,
    }
}

/// An output's joined picture, made again only when one of the two or their places change.
#[derive(Debug, Default)]
pub(crate) struct JoinedCursor {
    last: Option<Joined>,
}

#[derive(Debug)]
struct Joined {
    plain: Rc<[u8]>,
    decoration: Rc<[u8]>,
    places: Places,
    pixels: Rc<[u8]>,
}

impl JoinedCursor {
    /// `scene`'s two cursors as one picture, laid out as `layout`; `None` if they are no two
    /// pictures, or have fewer pixels than their sizes hold.
    pub(crate) fn join(
        &mut self,
        scene: &SceneSnapshot,
        layout: &JoinedLayout,
    ) -> Option<ScenePlanePicture> {
        let (plain, decoration) = pictures(scene)?;
        let places = layout.places;
        let kept = self.last.take().filter(|last| {
            Rc::ptr_eq(&last.plain, &plain.pixels)
                && Rc::ptr_eq(&last.decoration, &decoration.pixels)
                && last.places == places
        });
        let joined = match kept {
            Some(kept) => kept,
            None => Joined {
                plain: Rc::clone(&plain.pixels),
                decoration: Rc::clone(&decoration.pixels),
                places,
                pixels: blend(plain, decoration, &places)?,
            },
        };
        let pixels = Rc::clone(&joined.pixels);
        self.last = Some(joined);
        Some(ScenePlanePicture {
            pixels,
            size: places.size,
            corner: layout.corner,
        })
    }

    /// Drops the picture kept: the output shows none.
    pub(crate) fn forget(&mut self) {
        self.last = None;
    }
}

/// `plain` over `decoration` at their `places`, on nothing.
fn blend(plain: &SceneImage, decoration: &SceneImage, places: &Places) -> Option<Rc<[u8]>> {
    let (w, h) = (
        usize::try_from(places.size.w()).ok()?,
        usize::try_from(places.size.h()).ok()?,
    );
    let mut joined = vec![0; w.checked_mul(h)?.checked_mul(PIXEL)?];
    for (image, at) in [(decoration, places.decoration), (plain, places.plain)] {
        let (x, y) = (usize::try_from(at.0).ok()?, usize::try_from(at.1).ok()?);
        let row = usize::try_from(image.size.w()).ok()? * PIXEL;
        let rows = usize::try_from(image.size.h()).ok()?;
        let source = image.pixels.get(..row.checked_mul(rows)?)?;
        for (n, source) in source.chunks_exact(row.max(PIXEL)).enumerate() {
            let start = ((y + n) * w + x) * PIXEL;
            let under = joined.get_mut(start..start + row)?;
            let (under, _) = under.as_chunks_mut::<PIXEL>();
            let (tops, _) = source.as_chunks::<PIXEL>();
            for (under, top) in under.iter_mut().zip(tops) {
                over(top, under);
            }
        }
    }
    Some(joined.into())
}

/// The pixel `top` source-over `under`, both premultiplied, into `under`.
fn over(top: &[u8; PIXEL], under: &mut [u8; PIXEL]) {
    let through = 255 - u32::from(top[PIXEL - 1]);
    for (under, top) in under.iter_mut().zip(top) {
        let seen = (u32::from(*under) * through + 127) / 255;
        *under = u8::try_from(u32::from(*top) + seen).unwrap_or(u8::MAX);
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{Scale120, Transform};

    use super::*;
    use crate::elements::scene::{OverlayKey, SceneCursorDecoration};

    /// An output of `scale` (120ths) at the origin.
    fn output(scale: u32) -> OutputFrame {
        OutputFrame::new(
            Point::new(0, 0),
            Size::new(1200, 1200).expect("a size"),
            Scale120::from_wire(scale).expect("a scale"),
            Transform::Normal,
        )
        .expect("an output")
    }

    fn image(pixels: &Rc<[u8]>, (w, h): (i32, i32), at: (f64, f64)) -> SceneImage {
        SceneImage {
            key: OverlayKey(1),
            pixels: Rc::clone(pixels),
            size: Size::new(w, h).expect("a size"),
            loc: Point::new(at.0, at.1),
        }
    }

    /// `w` by `h` pixels of `pixel` (B, G, R, A).
    fn filled((w, h): (i32, i32), pixel: [u8; 4]) -> Rc<[u8]> {
        pixel.repeat((w * h) as usize).into()
    }

    /// The pointer at the pixel `at` of an output of `scale`: a plain cursor of 4x4 physical
    /// px, its hotspot at its corner, over a picture of `side` physical px about the pointer.
    fn scene(
        plain: &Rc<[u8]>,
        picture: &Rc<[u8]>,
        side: i32,
        scale: u32,
        at: (i32, i32),
    ) -> SceneSnapshot {
        let logical = f64::from(side) * 120.0 / f64::from(scale);
        let out = output(scale);
        let place = |x: i32, y: i32| {
            let at = out.physical_to_global(Point::new(x, y));
            (at.x(), at.y())
        };
        let corner = place(at.0 - side / 2, at.1 - side / 2);
        SceneSnapshot {
            cursor: Some(SceneCursor::Image(image(plain, (4, 4), place(at.0, at.1)))),
            cursor_decoration: Some(SceneCursorDecoration {
                size: Size::new(logical, logical).expect("a size"),
                replaces: false,
                brightness: 1.0,
                picture: image(picture, (side, side), corner),
            }),
            ..SceneSnapshot::default()
        }
    }

    /// The two pictures lie where the frame would composite them, and wherever the pointer
    /// goes they are as far from each other: the joined picture moves and is not made again.
    #[test]
    fn the_pictures_keep_their_places_as_the_pointer_moves() {
        let (plain, picture) = (filled((4, 4), [255; 4]), filled((11, 11), [0, 0, 128, 128]));
        for scale in [120, 150, 180, 210] {
            let out = output(scale);
            let mut joined = JoinedCursor::default();
            let mut shown: Option<(Places, Rc<[u8]>)> = None;
            for step in 0..200 {
                let at = (50 + step, 60 + 3 * step);
                let scene = scene(&plain, &picture, 11, scale, at);
                let layout = JoinedLayout::of(&scene, &out).expect("two pictures");
                let ScenePlanePicture { pixels, corner, .. } =
                    joined.join(&scene, &layout).expect("joined");
                assert_eq!((corner.x(), corner.y()), (at.0 - 5, at.1 - 5), "{at:?}");
                assert_eq!(layout.places.plain, (5, 5), "scale {scale} at {at:?}");
                let (places, first) =
                    shown.get_or_insert_with(|| (layout.places, Rc::clone(&pixels)));
                assert_eq!(*places, layout.places, "scale {scale} at {at:?}");
                assert!(Rc::ptr_eq(first, &pixels), "scale {scale} at {at:?}");
            }
        }
    }

    /// The plain cursor is over the picture, both premultiplied; the picture's light alone
    /// (alpha 0) stays light; around the two there is nothing.
    #[test]
    fn the_plain_cursor_is_over_the_picture() {
        let plain = filled((4, 4), [0, 64, 0, 128]);
        let picture: Rc<[u8]> = (0..6 * 6)
            .flat_map(|i| {
                if i < 18 {
                    [200, 0, 0, 200]
                } else {
                    [10, 20, 30, 0]
                }
            })
            .collect();
        let scene = scene(&plain, &picture, 6, 120, (20, 20));
        let layout = JoinedLayout::of(&scene, &output(120)).expect("two pictures");
        let joined = JoinedCursor::default()
            .join(&scene, &layout)
            .expect("joined");
        // The picture from (17, 17) to (23, 23), the plain cursor from (20, 20) to (24, 24).
        assert_eq!((joined.corner.x(), joined.corner.y()), (17, 17));
        assert_eq!((joined.size.w(), joined.size.h()), (7, 7));
        let at = |x: usize, y: usize| &joined.pixels[(y * 7 + x) * 4..][..4];
        assert_eq!(at(0, 0), [200, 0, 0, 200], "the picture alone");
        assert_eq!(at(0, 5), [10, 20, 30, 0], "its light alone");
        assert_eq!(
            at(3, 3),
            [5, 74, 15, 128],
            "the plain cursor over the light"
        );
        assert_eq!(at(6, 6), [0, 64, 0, 128], "the plain cursor alone");
        assert_eq!(at(6, 0), [0; 4], "neither");
        assert_eq!(
            over_one([0, 64, 0, 128], [200, 0, 0, 200]),
            [100, 64, 0, 228]
        );
    }

    fn over_one(top: [u8; 4], mut under: [u8; 4]) -> [u8; 4] {
        over(&top, &mut under);
        under
    }

    /// Another picture of either cursor is joined anew; after [`JoinedCursor::forget`] none is
    /// kept; pixels fewer than their size holds join nothing.
    #[test]
    fn the_joined_picture_follows_its_two_pictures() {
        let out = output(120);
        let (plain, picture) = (filled((4, 4), [255; 4]), filled((6, 6), [9; 4]));
        let mut joined = JoinedCursor::default();
        let mut join = |plain: &Rc<[u8]>, picture: &Rc<[u8]>| {
            let scene = scene(plain, picture, 6, 120, (20, 20));
            let layout = JoinedLayout::of(&scene, &out).expect("two pictures");
            joined.join(&scene, &layout).map(|j| j.pixels)
        };
        let first = join(&plain, &picture).expect("joined");
        let again = join(&plain, &picture).expect("joined");
        assert!(Rc::ptr_eq(&first, &again));
        let other = join(&plain, &filled((6, 6), [7; 4])).expect("joined");
        assert_ne!(first, other, "another picture");
        let other = join(&filled((4, 4), [3; 4]), &picture).expect("joined");
        assert_ne!(first, other, "another plain cursor");
        assert!(join(&plain, &filled((3, 3), [9; 4])).is_none(), "too few");
        joined.forget();
        assert!(joined.last.is_none());
    }

    /// No layout: without a decoration, with one that replaces the plain cursor, with a
    /// stretched one, and with a plain cursor that is no picture in memory.
    #[test]
    fn only_two_pictures_that_show_as_they_are_join() {
        let (plain, picture) = (filled((4, 4), [255; 4]), filled((6, 6), [9; 4]));
        let whole = || scene(&plain, &picture, 6, 120, (20, 20));
        assert!(JoinedLayout::of(&whole(), &output(120)).is_some());
        assert!(
            JoinedLayout::of(&whole(), &output(180)).is_none(),
            "stretched"
        );
        let mut alone = whole();
        alone.cursor_decoration = None;
        assert!(JoinedLayout::of(&alone, &output(120)).is_none());
        let mut replaced = whole();
        replaced.cursor_decoration.as_mut().expect("one").replaces = true;
        assert!(JoinedLayout::of(&replaced, &output(120)).is_none());
        let mut hidden = whole();
        hidden.cursor = None;
        assert!(JoinedLayout::of(&hidden, &output(120)).is_none());
    }
}
