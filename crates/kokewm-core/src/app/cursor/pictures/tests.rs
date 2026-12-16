// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 of a live cursor's pictures (m8-plan 3.2's kokewm-core rows; J-8436, J-8468): the same
//! items are the same picture, changed ones a new one from the next poll, the last two kept, two
//! outputs asking in either order getting the same pictures, the requests one a scale (the
//! latest wins, the ones it took the place of counted skipped), the scales let go, and the census
//! row of the pictures.

use koke_geom::Scale120;
use koke_policy::contract::ui::{UiFill, UiLength, UiNode, UiNodeId, UiStyle};
use koke_resource::census::Census;
use koke_ui::Item;

use super::{LivePictures, RasterCounts};
use crate::app::census_keys::CURSOR_POLICY_PICTURES;
use crate::app::cursor::declared::CursorId;
use crate::app::cursor::look::TreeLook;
use crate::app::cursor::raster::{HeldRaster, RasterRunner};
use crate::app::policy::images::{ImageBudget, ImageStore};

fn scale(wire: u32) -> Scale120 {
    Scale120::from_wire(wire).expect("a scale")
}

fn store() -> ImageStore<()> {
    ImageStore::new(
        &Census::default(),
        ImageBudget {
            bytes: 1 << 20,
            unpinned_bytes: 1 << 20,
            images: 16,
        },
    )
}

/// A 16 px red box's scene at opacity `opacity` (each another scene's items).
fn items(opacity: f32) -> Vec<Item> {
    let root = UiNode {
        style: Some(UiStyle {
            width: Some(UiLength::Px(16.0)),
            height: Some(UiLength::Px(16.0)),
            fill: Some(UiFill::Solid(0xFF00_00FF)),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(1))
    };
    let mut items = TreeLook::new(&root)
        .expect("a look")
        .scene()
        .items()
        .to_vec();
    for item in &mut items {
        item.opacity = opacity;
    }
    items
}

struct Bench {
    pictures: LivePictures,
    runner: HeldRaster,
    counts: RasterCounts,
    images: ImageStore<()>,
    census: Census,
}

impl Bench {
    fn new() -> Self {
        let census = Census::default();
        Self {
            pictures: LivePictures::new(CursorId(1), (16, 16), &census),
            runner: HeldRaster::default(),
            counts: RasterCounts::default(),
            images: store(),
            census,
        }
    }

    fn want(&mut self, at: u32, opacity: f32) -> super::Shown {
        self.pictures.want(
            scale(at),
            &items(opacity),
            &self.images,
            &mut self.runner,
            &mut self.counts,
        )
    }

    /// The runner's rasters taken in (the next frame's poll).
    fn take(&mut self) {
        for done in self.runner.poll() {
            self.pictures.take(done, &mut self.counts);
        }
    }
}

/// A scale's first picture is made at once (as a still tree's first), current; the same items
/// asked again are the same picture (one `Rc`) and rasterize nothing.
#[test]
fn the_same_items_are_the_same_picture() {
    let mut b = Bench::new();
    let first = b.want(120, 1.0);
    assert!(first.current);
    assert_eq!(b.counts.rasters, 1, "rasterized on the loop");
    assert_eq!(b.runner.ran, 0, "not on the runner");
    let again = b.want(120, 1.0);
    assert!(again.current);
    assert!(std::rc::Rc::ptr_eq(
        &first.picture.pixels,
        &again.picture.pixels
    ));
    assert_eq!((b.counts.rasters, b.runner.ran), (1, 0));
}

/// Changed items show the newest picture (behind) and are requested; their raster, taken in at
/// the next poll, is a new picture, current; the scale is behind until it comes.
#[test]
fn changed_items_are_a_new_picture_from_the_next_poll() {
    let mut b = Bench::new();
    let rest = b.want(120, 1.0);
    let behind = b.want(120, 0.5);
    assert!(!behind.current, "behind");
    assert!(std::rc::Rc::ptr_eq(
        &rest.picture.pixels,
        &behind.picture.pixels
    ));
    assert!(b.pictures.behind(scale(120)));
    b.take();
    assert!(!b.pictures.behind(scale(120)));
    let half = b.want(120, 0.5);
    assert!(half.current);
    assert!(!std::rc::Rc::ptr_eq(
        &rest.picture.pixels,
        &half.picture.pixels
    ));
    assert_eq!(half.picture.pixels[3], 128, "the half-opaque picture");
    assert_eq!(b.counts.rasters, 2);
}

/// The last two pictures are kept: a third's items push the first's out (asked again, they are
/// requested again), while two outputs at two times asking for the two kept in either order get
/// the same pictures and rasterize nothing.
#[test]
fn the_last_two_are_kept_and_either_order_gets_the_same() {
    let mut b = Bench::new();
    let _ = b.want(120, 1.0);
    let _ = b.want(120, 0.5);
    b.take();
    let one = b.want(120, 1.0).picture;
    let half = b.want(120, 0.5).picture;
    let ran = b.runner.ran;
    for (first, second) in [(1.0, 0.5), (0.5, 1.0)] {
        let x = b.want(120, first);
        let y = b.want(120, second);
        assert!(x.current && y.current);
        let (a, h) = if first == 1.0 { (x, y) } else { (y, x) };
        assert!(std::rc::Rc::ptr_eq(&a.picture.pixels, &one.pixels));
        assert!(std::rc::Rc::ptr_eq(&h.picture.pixels, &half.pixels));
    }
    assert_eq!(b.runner.ran, ran, "nothing rasterized again");
    let _ = b.want(120, 0.25);
    b.take();
    assert_eq!(b.pictures.recent(scale(120)).len(), 2);
    assert!(!b.want(120, 1.0).current, "the first went: requested again");
}

/// One request waits a scale: a newer one takes its place (the latest wins) and the one it took
/// the place of is counted skipped when the newer raster comes; items that wait already are not
/// asked for again; scales are apart.
#[test]
fn the_latest_request_wins_and_the_skipped_are_counted() {
    let mut b = Bench::new();
    let _ = b.want(120, 1.0);
    let _ = b.want(240, 1.0);
    b.runner.hold(true);
    let _ = b.want(120, 0.5);
    let _ = b.want(120, 0.5);
    let _ = b.want(120, 0.25);
    let _ = b.want(240, 0.5);
    b.runner.run();
    assert_eq!(b.runner.ran, 2, "one a scale");
    b.take();
    assert_eq!(
        b.counts.skipped, 1,
        "0.5 at 120 took the place of nothing, 0.25 of it"
    );
    assert!(b.want(120, 0.25).current);
    assert!(b.want(240, 0.5).current);
    assert!(!b.pictures.behind(scale(120)) && !b.pictures.behind(scale(240)));
}

/// The scales no output draws at are let go with their requests; a cursor that does not show
/// keeps its newest picture of each scale alone and asks for nothing more.
#[test]
fn scales_let_go_and_a_hidden_cursor_keeps_its_newest() {
    let mut b = Bench::new();
    let _ = b.want(120, 1.0);
    let _ = b.want(120, 0.5);
    b.take();
    let _ = b.want(240, 1.0);
    b.runner.hold(true);
    let _ = b.want(240, 0.5);
    b.pictures.retain_scales(&[scale(120)], &mut b.runner);
    assert!(!b.runner.waits(), "the request of 240 went");
    assert!(b.pictures.recent(scale(240)).is_empty());
    let newest = b.pictures.recent(scale(120))[1].clone();
    let _ = b.want(120, 0.25);
    b.pictures.hidden(&mut b.runner);
    assert!(!b.runner.waits(), "its request went");
    assert!(!b.pictures.behind(scale(120)));
    let kept = b.pictures.recent(scale(120));
    assert_eq!(kept.len(), 1);
    assert!(std::rc::Rc::ptr_eq(&kept[0].pixels, &newest.pixels));
}

/// A raster of another declaration of the same id is not taken in (its keys are its own), even
/// one numbered as a request of its own that waits.
#[test]
fn a_raster_of_another_declaration_is_dropped() {
    let mut b = Bench::new();
    let _ = b.want(120, 1.0);
    let _ = b.want(120, 0.5);
    let mut again = LivePictures::new(CursorId(1), (16, 16), &b.census);
    let mut held = HeldRaster::default();
    held.hold(true);
    let _ = again.want(scale(120), &items(1.0), &b.images, &mut held, &mut b.counts);
    let asked = again.want(
        scale(120),
        &items(0.25),
        &b.images,
        &mut held,
        &mut b.counts,
    );
    assert!(!asked.current, "its own request 1 waits");
    for done in b.runner.poll() {
        again.take(done, &mut b.counts);
    }
    assert_eq!(
        again.recent(scale(120)).len(),
        1,
        "the 0.5 raster, numbered 1 too, was the other declaration's"
    );
}

/// Census: the pictures' bytes are counted as `cursor.policy_pictures` while kept, and go with
/// them.
#[test]
fn the_pictures_are_counted_while_kept() {
    let mut b = Bench::new();
    let _ = b.want(120, 1.0);
    let _ = b.want(120, 0.5);
    b.take();
    let snapshot = b.census.snapshot();
    assert_eq!(snapshot.count(CURSOR_POLICY_PICTURES), 2);
    assert_eq!(snapshot.bytes(CURSOR_POLICY_PICTURES), 2 * 16 * 16 * 4);
    drop(b.pictures);
    assert_eq!(b.census.snapshot().count(CURSOR_POLICY_PICTURES), 0);
}
