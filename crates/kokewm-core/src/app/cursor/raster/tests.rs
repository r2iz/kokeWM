// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 of the cursor raster runners (m8-plan 3.2, J-8468): the worker rasterizes a job off the
//! loop and hands back what the loop would have made (its images read from the shared copies the
//! job carries), the held runner keeps one job a key until it runs, and a raster lost with the
//! worker's thread (a job that panicked) is asked again of the worker started in its place, or,
//! past its restarts, the newest picture shows as current (J-8639).

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use koke_geom::Scale120;
use koke_policy::contract::DeclareImage;
use koke_policy::contract::ui::{UiContent, UiFill, UiLength, UiNode, UiNodeId, UiStyle};
use koke_resource::census::Census;
use koke_ui::{Item, LayoutJob};

use super::{
    HeldRaster, MAX_RESTARTS, RasterJob, RasterKey, RasterOut, RasterRunner, WorkerRaster,
};
use crate::app::cursor::declared::CursorId;
use crate::app::cursor::look::{TreeLook, raster};
use crate::app::cursor::pictures::{LivePictures, RasterCounts, Shown};
use crate::app::policy::images::{ImageBudget, ImageKey, ImageStore};

/// How many of the next [`Crashing`] jobs of test `N` end the worker's thread (each test its
/// own, so that the tests that run at once never end each other's worker).
static CRASHES: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];

/// The app's raster job, which ends the worker's thread while its test's [`CRASHES`] last.
struct Crashing<const N: usize>(RasterJob);

impl<const N: usize> From<RasterJob> for Crashing<N> {
    fn from(job: RasterJob) -> Self {
        Self(job)
    }
}

impl<const N: usize> LayoutJob for Crashing<N> {
    type Done = RasterOut;
    type Kept = ();
    type Held = ();
    type Note = std::convert::Infallible;

    fn run(self, held: &(), kept: &mut ()) -> RasterOut {
        let crash = CRASHES[N]
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok();
        assert!(!crash, "a raster job that ends the worker's thread");
        self.0.run(held, kept)
    }

    fn apply(_: &mut (), note: Self::Note) {
        match note {}
    }
}

fn scale(wire: u32) -> Scale120 {
    Scale120::from_wire(wire).expect("a scale")
}

fn key(generation: u64) -> RasterKey {
    RasterKey {
        cursor: CursorId(1),
        generation,
        scale: scale(240),
    }
}

/// A store holding a 2x1 image (a red and a blue texel), and an 8x4 tree of that image.
fn image_tree() -> (ImageStore<()>, ImageKey, TreeLook) {
    let rgba: Vec<u8> = [[255, 0, 0, 255], [0, 0, 255, 255]]
        .into_iter()
        .flatten()
        .collect();
    let key = ImageKey::of(2, 1, 120, &rgba);
    let mut store = ImageStore::new(
        &Census::default(),
        ImageBudget {
            bytes: 1 << 20,
            unpinned_bytes: 1 << 20,
            images: 16,
        },
    );
    store
        .declare(DeclareImage {
            key: key.as_bytes().to_vec(),
            width: 2,
            height: 1,
            scale120: 120,
            rgba,
        })
        .expect("held");
    let root = UiNode {
        style: Some(UiStyle {
            width: Some(UiLength::Px(8.0)),
            height: Some(UiLength::Px(4.0)),
            ..UiStyle::default()
        }),
        content: UiContent::ImageKey(key.as_bytes().to_vec()),
        ..UiNode::new(UiNodeId(1))
    };
    (store, key, TreeLook::new(&root).expect("a look"))
}

fn job(store: &ImageStore<()>, key: &ImageKey, tree: &TreeLook) -> RasterJob {
    RasterJob {
        items: tree.scene().items().to_vec(),
        size: tree.size(),
        scale: scale(240),
        images: store.shared(key).into_iter().collect(),
    }
}

/// The worker rasterizes a job on its thread and hands back, with the request's number, the
/// items and the bytes the loop's raster of them makes, its image read from the job's shared
/// copy.
#[test]
fn the_worker_hands_back_the_loops_raster() {
    let (store, image, tree) = image_tree();
    let mut worker = WorkerRaster::default();
    assert!(worker.runs());
    worker.request(key(1), 7, job(&store, &image, &tree));
    assert!(worker.wait(Duration::from_secs(10)), "finished");
    let mut polled = worker.poll();
    assert_eq!(polled.len(), 1, "one raster");
    let done = polled.remove(0);
    assert_eq!((done.key, done.number), (key(1), 7));
    assert_eq!(done.out.items, tree.scene().items());
    let expected = raster(tree.scene().items(), tree.size(), scale(240), &store).into_picture();
    let drawn = done.out.raster.into_picture();
    assert_eq!((drawn.width, drawn.height), (16, 8));
    assert_eq!(drawn.pixels, expected.pixels);
    assert_eq!(&drawn.pixels[..4], [0, 0, 255, 255], "the red texel");
}

/// A cancelled key's raster is not handed back.
#[test]
fn a_cancelled_keys_raster_is_not_handed_back() {
    let (store, image, tree) = image_tree();
    let mut worker = WorkerRaster::default();
    worker.request(key(1), 1, job(&store, &image, &tree));
    assert!(worker.wait(Duration::from_secs(10)));
    worker.cancel(key(1));
    assert!(worker.poll().is_empty());
}

/// The held runner keeps the latest job of each key until it runs, and runs none twice.
#[test]
fn the_held_runner_keeps_the_latest_job_a_key() {
    let (store, image, tree) = image_tree();
    let mut held = HeldRaster::default();
    held.hold(true);
    held.request(key(1), 1, job(&store, &image, &tree));
    held.request(key(1), 2, job(&store, &image, &tree));
    held.request(key(2), 1, job(&store, &image, &tree));
    assert!(held.poll().is_empty());
    held.run();
    assert_eq!(held.ran, 2);
    let mut done: Vec<_> = held.poll().iter().map(|d| (d.key, d.number)).collect();
    done.sort_by_key(|(k, _)| k.generation);
    assert_eq!(done, [(key(1), 2), (key(2), 1)]);
}

/// A 16 px red box's scene at opacity `opacity` (each another scene's items).
fn box_items(opacity: f32) -> Vec<Item> {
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

/// A live cursor's pictures on a worker of [`Crashing`] jobs, as the frames ask for them.
struct Frames<const N: usize> {
    pictures: LivePictures,
    runner: WorkerRaster<Crashing<N>>,
    counts: RasterCounts,
    images: ImageStore<()>,
}

impl<const N: usize> Frames<N> {
    fn new() -> Self {
        let census = Census::default();
        Self {
            pictures: LivePictures::new(CursorId(1), (16, 16), &census),
            runner: WorkerRaster::new(),
            counts: RasterCounts::default(),
            images: image_tree().0,
        }
    }

    /// A frame's ask for the box at `opacity`, the rasters finished taken in first (as
    /// `DeclaredCursors::live_picture` does).
    fn frame(&mut self, opacity: f32) -> Shown {
        for done in self.runner.poll() {
            self.pictures.take(done, &mut self.counts);
        }
        self.pictures.want(
            scale(240),
            &box_items(opacity),
            &self.images,
            &mut self.runner,
            &mut self.counts,
        )
    }

    /// Waits up to 10 s for the worker's thread to end; whether it did.
    fn ended(&self) -> bool {
        for _ in 0..2000 {
            if self.runner.ended() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }
}

/// A raster lost with the worker's thread (its job panicked) is asked again of the worker
/// started in its place, so that its picture comes, current, and the output stops asking for
/// frames (WC-R3): the frame after the end asks again, the next takes it in.
#[test]
fn a_raster_lost_with_its_ended_thread_is_asked_again() {
    let mut frames = Frames::<0>::new();
    let first = frames.frame(1.0);
    assert!(first.current, "the first picture is made on the loop");
    CRASHES[0].store(1, Ordering::SeqCst);
    assert!(!frames.frame(0.5).current, "behind while it is rasterized");
    assert!(frames.ended(), "the job ended the worker's thread");
    assert!(!frames.frame(0.5).current, "asked again");
    assert!(
        frames.runner.wait(Duration::from_secs(10)),
        "the worker started anew rasterizes it"
    );
    let shown = frames.frame(0.5);
    assert!(shown.current, "the picture of the items asked for");
    assert_ne!(shown.picture, first.picture);
    assert_eq!(frames.counts.skipped, 1, "the lost request");
    assert!(frames.runner.runs());
}

/// Past [`MAX_RESTARTS`] the worker starts no more and the newest picture shows as current, so
/// that no output asks for frames for ever (WC-R3): a job that panics each time ends the
/// worker and the ones started anew, each once.
#[test]
fn past_its_restarts_the_newest_picture_shows_as_current() {
    let mut frames = Frames::<1>::new();
    let first = frames.frame(1.0);
    CRASHES[1].store(MAX_RESTARTS + 1, Ordering::SeqCst);
    assert!(!frames.frame(0.5).current);
    let mut asked = 1;
    let shown = loop {
        assert!(frames.ended(), "the job ended the worker's thread");
        let shown = frames.frame(0.5);
        if shown.current {
            break shown;
        }
        asked += 1;
        assert!(asked <= MAX_RESTARTS + 1, "the picture never came current");
    };
    assert_eq!(asked, MAX_RESTARTS + 1, "asked of each worker once");
    assert_eq!(
        CRASHES[1].load(Ordering::SeqCst),
        0,
        "each job ended its thread"
    );
    assert!(!frames.runner.runs(), "none starts from now on");
    assert_eq!(shown.picture, first.picture, "the newest it has");
}
